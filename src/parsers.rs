use crate::assets::AssetIndex;
use crate::models::{
    AgentMasteryView, CURRENCY_KINGDOM_CREDITS, CURRENCY_RADIANITE, CURRENCY_VP,
    CareerFormSummary, CareerHubView, DailyOfferView, DodgeEvent, EquippedWeapon,
    ExtendedStats, GameModeKind, KillPinView, LiveScoreInfo, LockState, MatchPhaseKind,
    MatchViewModel, NightMarketOfferView, PartyMemberView, PartyStack, PlayerRowView,
    PostMatchPlayerStat, PostMatchScoreboard, RankView, RecentMatchView, RoundDetailView,
    ServerPingView, SessionSummaryView, TeamCompSummary, TeamSummary, ThreatBadge,
    WalletBalanceView, classify_mode_kind, default_weapon_icon_url, fallback_agent_name,
    is_key_inline_weapon, opposite_side_label, rank_division, rank_name, resolve_map_fallback,
    resolve_mode_fallback, resolve_queue, side_label, weapon_category, weapon_sort_rank,
};
#[cfg(test)]
use crate::models::WEAPON_ORDER;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

const SKIN_SOCKET_ID: &str = "bcef87d6-209b-46c6-8b19-fbe40bd95abc";
const CHROMA_SOCKET_ID: &str = "3ad1b2b2-acdb-4524-852f-954a76ddae0b";
const LEVEL_SOCKET_ID: &str = "e7c63390-eda7-46e0-bb7a-a6abdacd2433";

const SENSITIVE_KEYS: &[&str] = &[
    "TeamMatchToken",
    "privateJwt",
    "accessToken",
    "token",
    "VoiceSessionID",
    "MUCName",
    "AllMUCName",
    "TeamMUCName",
    "TeamVoiceID",
    "ConnectionDetails",
];

#[derive(Debug, Default, Clone)]
pub struct PresenceBundle {
    pub names: HashMap<String, (String, String)>,
    pub parties: HashMap<String, String>,
    pub levels: HashMap<String, u32>,
    pub tiers: HashMap<String, u32>,
    pub live_scores: HashMap<String, (i32, i32)>,
    pub session_loop_states: HashMap<String, String>,
}

pub fn normalize_client_version(raw: &str) -> String {
    let raw = raw.trim();
    if raw.contains("shipping") {
        return raw.to_string();
    }
    if let Some(rest) = raw.strip_prefix("release-") {
        let parts: Vec<&str> = rest.splitn(2, '-').collect();
        if parts.len() == 2 && !parts[0].is_empty() && !parts[1].is_empty() {
            return format!("release-{}-shipping-{}", parts[0], parts[1]);
        }
    }
    raw.to_string()
}

pub fn is_release_version(raw: &str) -> bool {
    let Some(rest) = raw.trim().strip_prefix("release-") else {
        return false;
    };
    let mut segs = rest.split('.');
    matches!(
        (segs.next(), segs.next()),
        (Some(major), Some(minor_plus))
            if !major.is_empty()
                && major.chars().all(|c| c.is_ascii_digit())
                && minor_plus
                    .split('-')
                    .next()
                    .is_some_and(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_digit()))
    )
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ShooterLogInfo {
    pub version: Option<String>,
    pub region: Option<String>,
    pub shard: Option<String>,
}

pub fn parse_shooter_log(text: &str) -> ShooterLogInfo {
    let mut info = ShooterLogInfo::default();
    for line in text.lines() {
        if let Some(idx) = line.find("CI server version:") {
            let after = line[idx + "CI server version:".len()..].trim();
            if let Some(tok) = after.split_whitespace().next() {
                info.version = Some(normalize_client_version(tok));
            }
        }
        if let Some(idx) = line.find("https://glz-") {
            let rest = &line[idx + "https://glz-".len()..];
            if let Some((reg, tail)) = rest.split_once("-1.")
                && let Some((shard, _)) = tail.split_once(".a.pvp.net")
                && !reg.is_empty()
                && !shard.is_empty()
            {
                info.region = Some(reg.to_string());
                info.shard = Some(shard.to_string());
            }
        }
    }
    info
}

pub fn parse_game_pod(pod: Option<&str>) -> Option<String> {
    let pod = pod?;
    let idx = pod.rfind("-gp-")?;
    let rest = &pod[idx + 4..];
    let (city, num) = rest.rsplit_once('-')?;
    if !city.is_empty()
        && city.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !num.is_empty()
        && num.chars().all(|c| c.is_ascii_digit())
    {
        Some(city.to_string())
    } else {
        None
    }
}

pub fn parse_participants(js: &Value) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Some(list) = js.get("participants").and_then(Value::as_array) else {
        return out;
    };
    for p in list {
        let Some(puuid) = p.get("puuid").and_then(Value::as_str) else {
            continue;
        };
        let Some(name) = p.get("game_name").and_then(Value::as_str) else {
            continue;
        };
        if puuid.is_empty() || name.is_empty() {
            continue;
        }
        let tag = p
            .get("game_tag")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        out.insert(puuid.to_string(), (name.to_string(), tag));
    }
    out
}

pub fn parse_name_service(js: &Value) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Some(arr) = js.as_array() else {
        return out;
    };
    for entry in arr {
        let Some(puuid) = entry.get("Subject").and_then(Value::as_str) else {
            continue;
        };
        let Some(name) = entry.get("GameName").and_then(Value::as_str) else {
            continue;
        };
        if puuid.is_empty() || name.is_empty() {
            continue;
        }
        let tag = entry
            .get("TagLine")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        out.insert(puuid.to_string(), (name.to_string(), tag));
    }
    out
}

pub fn parse_account_xp_level(js: &Value) -> Option<u32> {
    js.get("Progress")
        .and_then(|p| p.get("Level"))
        .and_then(Value::as_u64)
        .map(|l| l as u32)
        .filter(|&l| l > 0)
}

pub fn decode_b64_lenient(raw: &str) -> Option<Vec<u8>> {
    let trimmed = raw.trim();
    let pad = (4 - (trimmed.len() % 4)) % 4;
    let padded = format!("{trimmed}{}", "=".repeat(pad));
    STANDARD.decode(padded).ok()
}

pub fn parse_presences_bundle(js: &Value) -> PresenceBundle {
    let mut bundle = PresenceBundle::default();
    let Some(list) = js.get("presences").and_then(Value::as_array) else {
        return bundle;
    };
    for p in list {
        if p.get("product").and_then(Value::as_str) != Some("valorant") {
            continue;
        }
        let Some(puuid) = p.get("puuid").and_then(Value::as_str) else {
            continue;
        };
        if puuid.is_empty() {
            continue;
        }
        if let Some(name) = p.get("game_name").and_then(Value::as_str)
            && !name.is_empty()
        {
            let tag = p
                .get("game_tag")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            bundle
                .names
                .insert(puuid.to_string(), (name.to_string(), tag));
        }
        if let Some(private_b64) = p.get("private").and_then(Value::as_str)
            && !private_b64.is_empty()
            && let Some(bytes) = decode_b64_lenient(private_b64)
            && let Ok(data) = serde_json::from_slice::<Value>(&bytes)
        {
            let pid = data
                .get("partyId")
                .and_then(Value::as_str)
                .or_else(|| {
                    data.get("partyPresenceData")
                        .and_then(|pp| pp.get("partyId"))
                        .and_then(Value::as_str)
                });
            if let Some(pid) = pid
                && !pid.is_empty()
            {
                bundle.parties.insert(puuid.to_string(), pid.to_string());
            }

            let lvl = data
                .get("accountLevel")
                .and_then(Value::as_u64)
                .or_else(|| {
                    data.get("playerPresenceData")
                        .and_then(|pp| pp.get("accountLevel"))
                        .and_then(Value::as_u64)
                })
                .map(|v| v as u32)
                .filter(|&v| v > 0);
            if let Some(l) = lvl {
                bundle.levels.insert(puuid.to_string(), l);
            }

            let tier = data
                .get("competitiveTier")
                .and_then(Value::as_u64)
                .or_else(|| {
                    data.get("playerPresenceData")
                        .and_then(|pp| pp.get("competitiveTier"))
                        .and_then(Value::as_u64)
                })
                .map(|v| v as u32)
                .filter(|&v| v > 0);
            if let Some(t) = tier {
                bundle.tiers.insert(puuid.to_string(), t);
            }

            let session_state = data
                .get("sessionLoopState")
                .and_then(Value::as_str)
                .or_else(|| {
                    data.get("matchPresenceData")
                        .and_then(|mp| mp.get("sessionLoopState"))
                        .and_then(Value::as_str)
                });
            if let Some(st) = session_state
                && !st.is_empty()
            {
                bundle
                    .session_loop_states
                    .insert(puuid.to_string(), st.to_string());
            }

            let ally_score = data
                .get("partyOwnerMatchScoreAllyTeam")
                .and_then(Value::as_i64)
                .or_else(|| {
                    data.get("matchPresenceData")
                        .and_then(|mp| mp.get("partyOwnerMatchScoreAllyTeam"))
                        .and_then(Value::as_i64)
                })
                .or_else(|| {
                    data.get("partyPresenceData")
                        .and_then(|pp| pp.get("partyOwnerMatchScoreAllyTeam"))
                        .and_then(Value::as_i64)
                });
            let enemy_score = data
                .get("partyOwnerMatchScoreEnemyTeam")
                .and_then(Value::as_i64)
                .or_else(|| {
                    data.get("matchPresenceData")
                        .and_then(|mp| mp.get("partyOwnerMatchScoreEnemyTeam"))
                        .and_then(Value::as_i64)
                })
                .or_else(|| {
                    data.get("partyPresenceData")
                        .and_then(|pp| pp.get("partyOwnerMatchScoreEnemyTeam"))
                        .and_then(Value::as_i64)
                });
            if let (Some(a), Some(e)) = (ally_score, enemy_score) {
                bundle
                    .live_scores
                    .insert(puuid.to_string(), (a as i32, e as i32));
            }
        }
    }
    bundle
}

#[cfg(test)]
pub fn parse_presences(js: &Value) -> (HashMap<String, (String, String)>, HashMap<String, String>) {
    let b = parse_presences_bundle(js);
    (b.names, b.parties)
}

pub fn summarize_mmr(
    mmr: &Value,
    match_season_id: Option<&str>,
    active_season_id: Option<&str>,
) -> Option<ExtendedStats> {
    if mmr.is_null()
        || mmr
            .get("IsActRankBadgeHidden")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        return None;
    }

    let seasons = mmr
        .get("QueueSkills")
        .and_then(|q| q.get("competitive"))
        .and_then(|c| c.get("SeasonalInfoBySeasonID"))
        .and_then(Value::as_object);

    let mut peak: u32 = 0;
    if let Some(map) = seasons {
        for s in map.values() {
            if let Some(ct) = s.get("CompetitiveTier").and_then(Value::as_u64) {
                peak = peak.max(ct as u32);
            }
            if let Some(rank_val) = s.get("Rank").and_then(Value::as_u64) {
                peak = peak.max(rank_val as u32);
            }
            if let Some(wbt) = s.get("WinsByTier").and_then(Value::as_object) {
                for k in wbt.keys() {
                    if let Ok(tier_val) = k.parse::<u32>() {
                        peak = peak.max(tier_val);
                    }
                }
            }
        }
    }

    let latest = mmr.get("LatestCompetitiveUpdate");
    if let Some(lat_tier) = latest
        .and_then(|l| l.get("TierAfterUpdate"))
        .and_then(Value::as_u64)
    {
        peak = peak.max(lat_tier as u32);
    }

    let latest_season = latest
        .and_then(|l| l.get("SeasonID"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    let cur = match_season_id
        .filter(|s| !s.is_empty())
        .and_then(|sid| seasons.and_then(|m| m.get(sid)))
        .or_else(|| {
            active_season_id
                .filter(|s| !s.is_empty())
                .and_then(|sid| seasons.and_then(|m| m.get(sid)))
        })
        .or_else(|| latest_season.and_then(|sid| seasons.and_then(|m| m.get(sid))))
        .or_else(|| {
            seasons.and_then(|m| {
                m.values()
                    .filter(|v| {
                        v.get("NumberOfGames")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            > 0
                            || v.get("CompetitiveTier")
                                .and_then(Value::as_u64)
                                .unwrap_or(0)
                                > 0
                            || v.get("Rank").and_then(Value::as_u64).unwrap_or(0) > 0
                    })
                    .max_by_key(|v| {
                        (
                            v.get("CompetitiveTier")
                                .and_then(Value::as_u64)
                                .or_else(|| v.get("Rank").and_then(Value::as_u64))
                                .unwrap_or(0),
                            v.get("NumberOfGames")
                                .and_then(Value::as_u64)
                                .unwrap_or(0),
                        )
                    })
            })
        });

    let cur_tier = cur
        .and_then(|c| {
            c.get("CompetitiveTier")
                .and_then(Value::as_u64)
                .filter(|&t| t > 0)
                .or_else(|| c.get("Rank").and_then(Value::as_u64).filter(|&t| t > 0))
        })
        .or_else(|| {
            latest
                .and_then(|l| l.get("TierAfterUpdate"))
                .and_then(Value::as_u64)
                .filter(|&t| t > 0)
        })
        .map(|t| t as u32);

    let rr = cur
        .and_then(|c| c.get("RankedRating"))
        .and_then(Value::as_i64)
        .or_else(|| {
            latest
                .and_then(|l| l.get("RankedRatingAfterUpdate"))
                .and_then(Value::as_i64)
        })
        .map(|n| n as i32);

    let games = cur
        .and_then(|c| c.get("NumberOfGames"))
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    let wins = cur
        .and_then(|c| c.get("NumberOfWins"))
        .and_then(Value::as_u64)
        .map(|n| n as u32);
    let win_rate = match (wins, games) {
        (Some(w), Some(g)) if g > 0 => Some(((100.0 * w as f64) / g as f64).round() as u32),
        _ => None,
    };
    let leaderboard = cur
        .and_then(|c| c.get("LeaderboardRank"))
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
        .map(|n| n as u32);

    if cur_tier.is_none() && rr.is_none() && peak == 0 && games.is_none() && leaderboard.is_none()
    {
        return None;
    }

    Some(ExtendedStats {
        current_tier: cur_tier,
        rr,
        peak_tier: peak,
        peak_name: rank_name(peak),
        games,
        wins,
        win_rate,
        leaderboard,
        win_streak: None,
    })
}

pub fn current_tier_from_mmr(
    mmr: &Value,
    match_season_id: Option<&str>,
    active_season_id: Option<&str>,
) -> Option<u32> {
    if mmr.is_null() {
        return None;
    }
    let seasons = mmr
        .get("QueueSkills")
        .and_then(|q| q.get("competitive"))
        .and_then(|c| c.get("SeasonalInfoBySeasonID"))
        .and_then(Value::as_object);
    let latest = mmr.get("LatestCompetitiveUpdate");
    let latest_season = latest
        .and_then(|l| l.get("SeasonID"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());

    let extract_tier = |entry: &Value| -> Option<u32> {
        entry
            .get("CompetitiveTier")
            .and_then(Value::as_u64)
            .filter(|&t| t > 0)
            .or_else(|| entry.get("Rank").and_then(Value::as_u64).filter(|&t| t > 0))
            .map(|t| t as u32)
    };

    match_season_id
        .filter(|s| !s.is_empty())
        .and_then(|sid| seasons.and_then(|m| m.get(sid)))
        .and_then(extract_tier)
        .or_else(|| {
            active_season_id
                .filter(|s| !s.is_empty())
                .and_then(|sid| seasons.and_then(|m| m.get(sid)))
                .and_then(extract_tier)
        })
        .or_else(|| {
            latest_season
                .and_then(|sid| seasons.and_then(|m| m.get(sid)))
                .and_then(extract_tier)
        })
        .or_else(|| {
            latest
                .and_then(|l| l.get("TierAfterUpdate"))
                .and_then(Value::as_u64)
                .filter(|&t| t > 0)
                .map(|t| t as u32)
        })
}

pub fn parse_henrik_mmr_v3(js: &Value, active_season_id: Option<&str>) -> Option<ExtendedStats> {
    let data = js.get("data")?;
    let current = data.get("current");
    let cur_tier = current
        .and_then(|c| c.get("tier"))
        .and_then(|t| t.get("id"))
        .and_then(Value::as_u64)
        .filter(|&t| t > 0)
        .map(|t| t as u32);
    let rr = current
        .and_then(|c| c.get("rr"))
        .and_then(Value::as_i64)
        .map(|v| v as i32);
    let leaderboard = current
        .and_then(|c| c.get("leaderboard_placement"))
        .and_then(|lp| lp.get("rank").or(Some(lp)))
        .and_then(Value::as_u64)
        .filter(|&v| v > 0)
        .map(|v| v as u32);

    let mut peak_tier = data
        .get("peak")
        .and_then(|p| p.get("tier"))
        .and_then(|t| t.get("id"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;

    let seasonal = data.get("seasonal").and_then(Value::as_array);
    if peak_tier == 0
        && let Some(arr) = seasonal
    {
        for item in arr {
            if let Some(et) = item
                .get("end_tier")
                .and_then(|t| t.get("id"))
                .and_then(Value::as_u64)
            {
                peak_tier = peak_tier.max(et as u32);
            }
            if let Some(wins_arr) = item.get("act_wins").and_then(Value::as_array) {
                for w in wins_arr {
                    if let Some(wid) = w.get("id").and_then(Value::as_u64) {
                        peak_tier = peak_tier.max(wid as u32);
                    }
                }
            }
        }
    }

    let season_entry = seasonal.and_then(|arr| {
        active_season_id
            .filter(|s| !s.is_empty())
            .and_then(|sid| {
                arr.iter().find(|item| {
                    item.get("season")
                        .and_then(|s| s.get("id"))
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.eq_ignore_ascii_case(sid))
                        && item.get("games").and_then(Value::as_u64).unwrap_or(0) > 0
                })
            })
            .or_else(|| {
                arr.iter()
                    .rev()
                    .find(|item| item.get("games").and_then(Value::as_u64).unwrap_or(0) > 0)
            })
    });

    let games = season_entry
        .and_then(|s| s.get("games"))
        .and_then(Value::as_u64)
        .map(|v| v as u32);
    let wins = season_entry
        .and_then(|s| s.get("wins"))
        .and_then(Value::as_u64)
        .map(|v| v as u32);
    let win_rate = match (wins, games) {
        (Some(w), Some(g)) if g > 0 => Some(((100.0 * w as f64) / g as f64).round() as u32),
        _ => None,
    };

    if cur_tier.is_none() && rr.is_none() && peak_tier == 0 && games.is_none() {
        return None;
    }

    Some(ExtendedStats {
        current_tier: cur_tier,
        rr,
        peak_tier,
        peak_name: rank_name(peak_tier),
        games,
        wins,
        win_rate,
        leaderboard,
        win_streak: None,
    })
}

pub fn merge_extended_stats(
    primary: Option<ExtendedStats>,
    fallback: Option<ExtendedStats>,
) -> Option<ExtendedStats> {
    match (primary, fallback) {
        (Some(mut a), Some(b)) => {
            if a.current_tier.unwrap_or(0) < 3 && b.current_tier.unwrap_or(0) >= 3 {
                a.current_tier = b.current_tier;
            }
            if a.rr.is_none() || (a.rr == Some(0) && b.rr.is_some_and(|r| r > 0)) {
                a.rr = b.rr.or(a.rr);
            }
            if b.peak_tier > a.peak_tier {
                a.peak_tier = b.peak_tier;
                a.peak_name = b.peak_name;
            }
            if a.games.unwrap_or(0) == 0 && b.games.unwrap_or(0) > 0 {
                a.games = b.games;
                a.wins = b.wins;
                a.win_rate = b.win_rate;
            }
            if a.leaderboard.is_none() {
                a.leaderboard = b.leaderboard;
            }
            if a.win_streak.is_none() {
                a.win_streak = b.win_streak;
            }
            Some(a)
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

pub fn parse_henrik_account_v2(js: &Value) -> Option<u32> {
    js.get("data")?
        .get("account_level")?
        .as_u64()
        .map(|v| v as u32)
        .filter(|&v| v > 0)
}

pub fn current_season_id(players: &[Value]) -> Option<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for p in players {
        if let Some(sid) = p
            .get("SeasonalBadgeInfo")
            .and_then(|b| b.get("SeasonID"))
            .and_then(Value::as_str)
            && !sid.is_empty()
        {
            if !counts.contains_key(sid) {
                order.push(sid.to_string());
            }
            *counts.entry(sid.to_string()).or_insert(0) += 1;
        }
    }
    order
        .into_iter()
        .max_by_key(|sid| counts.get(sid).copied().unwrap_or(0))
}

fn shorten_skin_name(skin_name: &str, weapon_name: &str, is_default: bool) -> String {
    if is_default {
        return "Standard".to_string();
    }
    if let Some(stripped) = skin_name.strip_suffix(&format!(" {weapon_name}")) {
        return stripped.trim().to_string();
    }
    skin_name.to_string()
}

/// Parses BOTH `/pregame/v1/matches/{id}/loadouts` and `/core-game/v1/matches/{id}/loadouts`
/// strictly for `allowed_puuids`.
pub fn parse_loadouts(
    js: &Value,
    allowed_puuids: &HashSet<String>,
    assets: &AssetIndex,
) -> HashMap<String, Vec<EquippedWeapon>> {
    let mut out = HashMap::new();
    let Some(loadouts) = js.get("Loadouts").and_then(Value::as_array) else {
        return out;
    };

    for entry in loadouts {
        let loadout_obj = entry.get("Loadout").unwrap_or(entry);
        let Some(subject) = loadout_obj.get("Subject").and_then(Value::as_str) else {
            continue;
        };
        if !allowed_puuids.contains(subject) {
            continue;
        }
        let Some(items) = loadout_obj.get("Items").and_then(Value::as_object) else {
            continue;
        };

        let mut weapons = Vec::new();
        for (item_key, item_val) in items {
            let weapon_uuid = item_val
                .get("ID")
                .and_then(Value::as_str)
                .unwrap_or(item_key)
                .to_ascii_lowercase();

            let Some(weapon_meta) = assets.weapons.weapons.get(&weapon_uuid) else {
                continue;
            };
            let weapon_name = weapon_meta.name.clone();
            let sockets = item_val.get("Sockets").and_then(Value::as_object);

            let mut matched_skin_uuid: Option<String> = None;
            let mut matched_chroma_icon: Option<String> = None;
            let mut matched_chroma_name: Option<String> = None;

            if let Some(sock_map) = sockets {
                if let Some(chroma_id) = sock_map
                    .get(CHROMA_SOCKET_ID)
                    .and_then(|s| s.get("Item"))
                    .and_then(|i| i.get("ID"))
                    .and_then(Value::as_str)
                {
                    let cid = chroma_id.to_ascii_lowercase();
                    if let Some(cl) = assets.weapons.chroma_to_skin.get(&cid) {
                        matched_skin_uuid = Some(cl.skin_uuid.clone());
                        matched_chroma_icon = cl.icon_url.clone();
                        matched_chroma_name = cl.display_name.clone();
                    }
                }

                if matched_skin_uuid.is_none()
                    && let Some(skin_id) = sock_map
                        .get(SKIN_SOCKET_ID)
                        .and_then(|s| s.get("Item"))
                        .and_then(|i| i.get("ID"))
                        .and_then(Value::as_str)
                {
                    let sid = skin_id.to_ascii_lowercase();
                    if assets.weapons.skins.contains_key(&sid) {
                        matched_skin_uuid = Some(sid);
                    }
                }

                if matched_skin_uuid.is_none() {
                    for sock_val in sock_map.values() {
                        let Some(id) = sock_val
                            .get("Item")
                            .and_then(|i| i.get("ID"))
                            .and_then(Value::as_str)
                        else {
                            continue;
                        };
                        let id_lower = id.to_ascii_lowercase();
                        if let Some(cl) = assets.weapons.chroma_to_skin.get(&id_lower) {
                            matched_skin_uuid = Some(cl.skin_uuid.clone());
                            matched_chroma_icon = cl.icon_url.clone();
                            matched_chroma_name = cl.display_name.clone();
                            break;
                        }
                        if assets.weapons.skins.contains_key(&id_lower) {
                            matched_skin_uuid = Some(id_lower);
                            break;
                        }
                    }
                }

                if matched_skin_uuid.is_none() {
                    if let Some(lvl_id) = sock_map
                        .get(LEVEL_SOCKET_ID)
                        .and_then(|s| s.get("Item"))
                        .and_then(|i| i.get("ID"))
                        .and_then(Value::as_str)
                        && let Some(sid) =
                            assets.weapons.level_to_skin.get(&lvl_id.to_ascii_lowercase())
                    {
                        matched_skin_uuid = Some(sid.clone());
                    } else {
                        for sock_val in sock_map.values() {
                            if let Some(id) = sock_val
                                .get("Item")
                                .and_then(|i| i.get("ID"))
                                .and_then(Value::as_str)
                                && let Some(sid) =
                                    assets.weapons.level_to_skin.get(&id.to_ascii_lowercase())
                            {
                                matched_skin_uuid = Some(sid.clone());
                                break;
                            }
                        }
                    }
                }
            }

            let skin_meta = matched_skin_uuid
                .as_deref()
                .and_then(|sid| assets.weapons.skins.get(sid));

            let is_default = skin_meta.map(|s| s.is_default).unwrap_or(true);
            let skin_name = if let Some(sm) = skin_meta {
                if is_default {
                    format!("Standard {weapon_name}")
                } else if let Some(cn) = matched_chroma_name
                    && !cn.is_empty()
                    && cn != sm.name
                {
                    cn
                } else {
                    sm.name.clone()
                }
            } else {
                format!("Standard {weapon_name}")
            };

            let icon_url = if is_default {
                weapon_meta
                    .default_icon_url
                    .clone()
                    .or_else(|| Some(default_weapon_icon_url(&weapon_uuid)))
            } else {
                matched_chroma_icon
                    .or_else(|| skin_meta.and_then(|s| s.icon_url.clone()))
                    .or_else(|| weapon_meta.default_icon_url.clone())
                    .or_else(|| Some(default_weapon_icon_url(&weapon_uuid)))
            };

            let (rarity_name, rarity_color_hex) = if is_default {
                (None, None)
            } else if let Some(ct) = skin_meta
                .and_then(|s| s.content_tier_uuid.as_deref())
                .and_then(|id| assets.content_tiers.get(id))
            {
                (Some(ct.dev_name.clone()), ct.highlight_color.clone())
            } else {
                (None, None)
            };

            let category = weapon_category(&weapon_uuid).to_string();
            weapons.push(EquippedWeapon {
                short_skin_name: shorten_skin_name(&skin_name, &weapon_name, is_default),
                is_key_inline: is_key_inline_weapon(&weapon_uuid),
                weapon_uuid,
                weapon_name,
                category,
                skin_name,
                icon_url,
                is_default,
                rarity_name,
                rarity_color_hex,
            });
        }

        weapons.sort_by_key(|w| weapon_sort_rank(&w.weapon_uuid));
        out.insert(subject.to_string(), weapons);
    }

    out
}

#[derive(Default)]
pub struct ExtraPlayerSources<'a> {
    pub presences: Option<&'a PresenceBundle>,
    pub my_account_xp_level: Option<u32>,
    pub henrik_levels: Option<&'a HashMap<String, u32>>,
    pub meta: Option<&'a crate::meta::MetaIndex>,
}

fn build_team_rows(
    players: &[Value],
    my_puuid: &str,
    names: &HashMap<String, (String, String)>,
    parties: &HashMap<String, String>,
    party_letters: &HashMap<String, String>,
    extended: &HashMap<String, ExtendedStats>,
    loadouts: &HashMap<String, Vec<EquippedWeapon>>,
    assets: &AssetIndex,
    extra: &ExtraPlayerSources<'_>,
    force_locked: bool,
) -> (Vec<PlayerRowView>, TeamSummary) {
    let mut rows = Vec::with_capacity(players.len());
    let mut locked_count = 0usize;
    let mut ranked_tiers: Vec<u32> = Vec::new();
    let mut stack_members: HashMap<String, Vec<String>> = HashMap::new();
    let mut stack_order: Vec<String> = Vec::new();

    for p in players {
        let subj = p.get("Subject").and_then(Value::as_str).unwrap_or("");
        let ident = p.get("PlayerIdentity").unwrap_or(&Value::Null);
        let badge = p.get("SeasonalBadgeInfo").unwrap_or(&Value::Null);
        let is_me = subj == my_puuid;

        let hidden_name =
            ident.get("Incognito").and_then(Value::as_bool).unwrap_or(false) && !is_me;
        let hidden_level = ident
            .get("HideAccountLevel")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            && !is_me;

        let nm = if hidden_name { None } else { names.get(subj) };
        let level = if hidden_level {
            None
        } else {
            ident
                .get("AccountLevel")
                .and_then(Value::as_u64)
                .map(|v| v as u32)
                .filter(|&v| v > 0)
                .or_else(|| if is_me { extra.my_account_xp_level } else { None })
                .or_else(|| {
                    extra
                        .presences
                        .and_then(|pr| pr.levels.get(subj).copied())
                        .filter(|&v| v > 0)
                })
                .or_else(|| {
                    extra
                        .henrik_levels
                        .and_then(|hl| hl.get(subj).copied())
                        .filter(|&v| v > 0)
                })
        };

        let lock_state = if force_locked {
            locked_count += 1;
            LockState::Locked
        } else {
            let sel = p
                .get("CharacterSelectionState")
                .and_then(Value::as_str)
                .unwrap_or("");
            match sel {
                "locked" => {
                    locked_count += 1;
                    LockState::Locked
                }
                "selected" => LockState::Selecting,
                _ => LockState::None,
            }
        };

        let ext = extended.get(subj).cloned();
        let raw_tier = p
            .get("CompetitiveTier")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let badge_tier = badge
            .get("Rank")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let tier = if raw_tier >= 3 {
            raw_tier
        } else if let Some(et) = ext.as_ref().and_then(|e| e.current_tier).filter(|&t| t >= 3) {
            et
        } else if let Some(pt) = extra
            .presences
            .and_then(|pr| pr.tiers.get(subj).copied())
            .filter(|&t| t >= 3)
        {
            pt
        } else if badge_tier >= 3 {
            badge_tier
        } else {
            0
        };

        if tier >= 3 {
            ranked_tiers.push(tier);
        }

        let char_id_raw = p
            .get("CharacterID")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let agent_id = (!char_id_raw.is_empty()).then_some(char_id_raw.clone());
        let asset_agent = agent_id.as_deref().and_then(|id| assets.agents.get(id));
        let agent_name = asset_agent
            .map(|a| a.name.clone())
            .or_else(|| {
                agent_id
                    .as_deref()
                    .and_then(fallback_agent_name)
                    .map(str::to_string)
            });
        let agent_role = asset_agent.and_then(|a| a.role.clone());
        let agent_role_icon_url = asset_agent.and_then(|a| a.role_icon_url.clone());

        let card_id = ident
            .get("PlayerCardID")
            .and_then(Value::as_str)
            .map(|s| s.to_ascii_lowercase());
        let card_asset = card_id.as_deref().and_then(|id| assets.playercards.get(id));
        let card_wide_url = card_asset.and_then(|c| c.wide_art.clone());
        let card_small_url = card_asset.and_then(|c| c.small_art.clone());

        let player_title = ident
            .get("PlayerTitleID")
            .and_then(Value::as_str)
            .map(|s| s.to_ascii_lowercase())
            .and_then(|tid| assets.playertitles.get(&tid).cloned());

        let rank_color_hex = assets.tiers.get(&tier).and_then(|t| t.color.clone());

        let party = parties
            .get(subj)
            .and_then(|pid| party_letters.get(pid))
            .cloned();
        if let Some(letter) = &party {
            if !stack_members.contains_key(letter) {
                stack_order.push(letter.clone());
            }
            stack_members
                .entry(letter.clone())
                .or_default()
                .push(subj.to_string());
        }

        let leaderboard = badge
            .get("LeaderboardRank")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .map(|n| n as u32)
            .or_else(|| ext.as_ref().and_then(|e| e.leaderboard));

        let is_captain = p
            .get("IsCaptain")
            .and_then(Value::as_bool)
            .or_else(|| p.get("IsPartyOwner").and_then(Value::as_bool))
            .unwrap_or(false);

        let win_streak = ext.as_ref().and_then(|e| e.win_streak);
        let mut row = PlayerRowView {
            puuid: subj.to_string(),
            is_me,
            is_captain,
            name: nm.map(|x| x.0.clone()),
            tag: nm.map(|x| x.1.clone()),
            name_hidden: hidden_name,
            level,
            agent_id,
            agent_name,
            agent_role,
            agent_role_icon_url,
            card_wide_url,
            card_small_url,
            player_title,
            lock_state,
            rank: RankView {
                tier,
                name: rank_name(tier),
                division: rank_division(tier).to_string(),
                ranked: tier >= 3,
                leaderboard,
                color_hex: rank_color_hex,
            },
            party,
            extended: ext,
            win_streak,
            threats: Vec::new(),
            encounter: None,
            loadout: loadouts.get(subj).cloned().unwrap_or_default(),
        };
        row.threats = compute_threat_badges(&row);
        rows.push(row);
    }

    let avg_tier = if ranked_tiers.is_empty() {
        None
    } else {
        let sum: u32 = ranked_tiers.iter().sum();
        Some(sum as f64 / ranked_tiers.len() as f64)
    };
    let avg_rank = avg_tier.map(|avg| rank_name(avg.round() as u32));
    let stacks = stack_order
        .into_iter()
        .filter_map(|letter| {
            stack_members
                .remove(&letter)
                .map(|members| PartyStack { letter, members })
        })
        .collect();

    let comp = compute_team_comp(&rows);
    let summary = TeamSummary {
        locked: locked_count,
        total: rows.len(),
        ranked_count: ranked_tiers.len(),
        avg_tier: avg_tier.map(|v| (v * 100.0).round() / 100.0),
        avg_rank,
        stacks,
        comp,
    };
    (rows, summary)
}

pub fn compute_team_comp(rows: &[PlayerRowView]) -> TeamCompSummary {
    let mut comp = TeamCompSummary::default();
    let mut picked = 0usize;
    for r in rows {
        let Some(role) = r.agent_role.as_deref() else {
            continue;
        };
        picked += 1;
        match role.to_ascii_lowercase().as_str() {
            "duelist" => comp.duelists += 1,
            "initiator" => comp.initiators += 1,
            "controller" => comp.controllers += 1,
            "sentinel" => comp.sentinels += 1,
            _ => {}
        }
    }
    if picked >= 3 && comp.controllers == 0 {
        comp.missing_warnings.push("NO SMOKES".to_string());
    }
    if picked >= 4 {
        if comp.initiators == 0 {
            comp.missing_warnings.push("NO INIT".to_string());
        }
        if comp.sentinels == 0 {
            comp.missing_warnings.push("NO SENT".to_string());
        }
    }
    comp
}

/// Computes non-intrusive threat & carry radar badges for any player row.
pub fn compute_threat_badges(row: &PlayerRowView) -> Vec<ThreatBadge> {
    let mut badges = Vec::new();
    let lv = row.level.unwrap_or(0);
    let wr = row.extended.as_ref().and_then(|e| e.win_rate).unwrap_or(0);
    let games = row.extended.as_ref().and_then(|e| e.games).unwrap_or(0);

    let low_lvl_smurf = lv > 0 && lv < 45 && row.rank.tier >= 12;
    let high_wr_smurf = lv > 0 && lv < 85 && wr >= 64 && games >= 8;
    if low_lvl_smurf || high_wr_smurf {
        badges.push(ThreatBadge {
            code: "SMURF".into(),
            label: "SMURF RISK".into(),
            tone: "crimson".into(),
            detail: format!("LV {} • {}% WR ({}G)", lv, wr, games),
        });
    } else if wr >= 58 && games >= 12 {
        badges.push(ThreatBadge {
            code: "HIGH_WR".into(),
            label: format!("{wr}% WR"),
            tone: "teal".into(),
            detail: format!("Strong win rate across {games} games"),
        });
    }

    if let Some(streak) = row.win_streak.filter(|&s| s >= 3) {
        badges.push(ThreatBadge {
            code: "STREAK".into(),
            label: format!("{streak}W STREAK"),
            tone: "amber".into(),
            detail: format!("On a {streak}-game competitive win streak"),
        });
    }

    if let Some(ext) = row.extended.as_ref()
        && let Some(gap) = ext.peak_gap(row.rank.tier)
        && gap >= 3
    {
        badges.push(ThreatBadge {
            code: "PEAK_GAP".into(),
            label: format!("PEAK +{gap}"),
            tone: "gold".into(),
            detail: format!("Former {} now in {}", ext.peak_name, row.rank.name),
        });
    }

    badges.truncate(3);
    badges
}

pub fn is_tactical_half_queue(queue_id: &str) -> bool {
    !matches!(
        queue_id.to_ascii_lowercase().as_str(),
        "range" | "deathmatch" | "hurm" | "ggteam" | "snowball" | "onefa"
    )
}

pub fn compute_live_score_info(queue_id: &str, ally_score: i32, enemy_score: i32) -> LiveScoreInfo {
    let ally = ally_score.max(0);
    let enemy = enemy_score.max(0);
    let total_rounds = ally + enemy;

    if !is_tactical_half_queue(queue_id) {
        return LiveScoreInfo {
            ally_score: ally,
            enemy_score: enemy,
            total_rounds,
            halftime_swapped: false,
            is_overtime: false,
            half_label: String::new(),
        };
    }

    let q_lower = queue_id.to_ascii_lowercase();
    let (halftime_swapped, is_overtime) = match q_lower.as_str() {
        "swiftplay" => {
            if total_rounds >= 8 {
                (false, true)
            } else {
                (total_rounds >= 4, false)
            }
        }
        "spikerush" => {
            if total_rounds >= 6 {
                (false, true)
            } else {
                (total_rounds >= 3, false)
            }
        }
        _ => {
            if total_rounds >= 24 {
                ((total_rounds - 24) % 2 == 1, true)
            } else {
                (total_rounds >= 12, false)
            }
        }
    };

    let half_label = if is_overtime {
        "OT".to_string()
    } else if halftime_swapped {
        "2ND HALF".to_string()
    } else {
        "1ST HALF".to_string()
    };

    LiveScoreInfo {
        ally_score: ally,
        enemy_score: enemy,
        total_rounds,
        halftime_swapped,
        is_overtime,
        half_label,
    }
}

pub fn side_labels_for_match(
    queue_id: &str,
    ally_team_id: Option<&str>,
    swap_sides: bool,
    halftime_swapped: bool,
) -> (String, String) {
    if !is_tactical_half_queue(queue_id) {
        return ("N/A".to_string(), "N/A".to_string());
    }
    let ally_side = side_label(ally_team_id, swap_sides ^ halftime_swapped).to_string();
    let enemy_side = opposite_side_label(&ally_side).to_string();
    (ally_side, enemy_side)
}

pub fn apply_live_score_and_halftime(
    vm: &mut MatchViewModel,
    presences: &PresenceBundle,
    my_puuid: &str,
    swap_sides: bool,
) {
    if vm.phase_kind != MatchPhaseKind::LiveMatch {
        return;
    }
    if matches!(
        vm.mode_kind,
        GameModeKind::ShootingRange | GameModeKind::Deathmatch
    ) {
        vm.live_score = None;
        vm.ally_side_label = "N/A".to_string();
        vm.enemy_side_label = "N/A".to_string();
        return;
    }
    let in_menus = presences
        .session_loop_states
        .get(my_puuid)
        .is_some_and(|s| s.eq_ignore_ascii_case("MENUS"));
    let halftime_swapped = if !in_menus
        && let Some(&(ally, enemy)) = presences.live_scores.get(my_puuid)
    {
        let info = compute_live_score_info(&vm.queue_id, ally, enemy);
        let swapped = info.halftime_swapped;
        vm.live_score = Some(info);
        swapped
    } else {
        vm.live_score
            .as_ref()
            .is_some_and(|ls| ls.halftime_swapped)
    };
    let (ally_side, enemy_side) = if vm.mode_kind == GameModeKind::CustomSetup && vm.enemies.is_empty() {
        ("N/A".to_string(), "N/A".to_string())
    } else {
        side_labels_for_match(
            &vm.queue_id,
            vm.ally_team_id.as_deref(),
            swap_sides,
            halftime_swapped,
        )
    };
    vm.ally_side_label = ally_side;
    vm.enemy_side_label = enemy_side;
}

fn assign_party_letters(players: &[Value], parties: &HashMap<String, String>) -> HashMap<String, String> {
    let mut party_order: Vec<String> = Vec::new();
    let mut by_party: HashMap<String, Vec<String>> = HashMap::new();
    for p in players {
        if let Some(subj) = p.get("Subject").and_then(Value::as_str)
            && let Some(pid) = parties.get(subj)
        {
            if !by_party.contains_key(pid) {
                party_order.push(pid.clone());
            }
            by_party
                .entry(pid.clone())
                .or_default()
                .push(subj.to_string());
        }
    }
    let mut letters = HashMap::new();
    for pid in party_order {
        if by_party.get(&pid).is_some_and(|m| m.len() >= 2) {
            let letter = ((b'A' + (letters.len() as u8)) as char).to_string();
            letters.insert(pid, letter);
        }
    }
    letters
}

#[allow(clippy::too_many_arguments)]
pub fn build_pregame_view_model(
    match_json: &Value,
    my_puuid: &str,
    names: &HashMap<String, (String, String)>,
    parties: &HashMap<String, String>,
    extended: &HashMap<String, ExtendedStats>,
    loadouts: &HashMap<String, Vec<EquippedWeapon>>,
    assets: &AssetIndex,
    extra: &ExtraPlayerSources<'_>,
    swap_sides: bool,
) -> MatchViewModel {
    let ally = match_json.get("AllyTeam").unwrap_or(&Value::Null);
    let ally_team_id = ally
        .get("TeamID")
        .and_then(Value::as_str)
        .map(str::to_string);
    let ally_players = ally
        .get("Players")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let enemy = match_json.get("EnemyTeam").unwrap_or(&Value::Null);
    let enemy_team_id = enemy
        .get("TeamID")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| match ally_team_id.as_deref() {
            Some("Blue") => Some("Red".to_string()),
            Some("Red") => Some("Blue".to_string()),
            _ => None,
        });
    let enemy_players = enemy
        .get("Players")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut all_players = Vec::with_capacity(ally_players.len() + enemy_players.len());
    all_players.extend_from_slice(ally_players);
    all_players.extend_from_slice(enemy_players);
    let letters = assign_party_letters(&all_players, parties);

    let (allies, ally_summary) = build_team_rows(
        ally_players,
        my_puuid,
        names,
        parties,
        &letters,
        extended,
        loadouts,
        assets,
        extra,
        false,
    );
    let (enemies, enemy_summary) = build_team_rows(
        enemy_players,
        my_puuid,
        names,
        parties,
        &letters,
        extended,
        loadouts,
        assets,
        extra,
        false,
    );

    let map_id = match_json
        .get("MapID")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let map_asset = assets.maps.get(&map_id);
    let map_name = map_asset
        .map(|m| m.name.clone())
        .unwrap_or_else(|| resolve_map_fallback(&map_id));
    let map_splash_url = map_asset.and_then(|m| m.splash_url.clone());

    let queue_id = match_json
        .get("QueueID")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let queue_name = resolve_queue(&queue_id);
    let mode_kind = classify_mode_kind(&queue_id, "", "", &map_id);
    let pod_id = match_json
        .get("GamePodID")
        .and_then(Value::as_str)
        .map(str::to_string);
    let server_city = parse_game_pod(pod_id.as_deref());
    let seconds_left = match_json
        .get("PhaseTimeRemainingNS")
        .and_then(Value::as_f64)
        .map(|ns| (ns / 1e9 * 10.0).round() / 10.0);

    let (ally_side, enemy_side) = side_labels_for_match(&queue_id, ally_team_id.as_deref(), swap_sides, false);

    let comp_suggestions = crate::meta::compute_smart_comp_suggestions(
        &map_id,
        &allies,
        ally_summary.avg_tier,
        extra.meta,
    );

    MatchViewModel {
        phase_kind: MatchPhaseKind::Pregame,
        mode_kind,
        match_id: match_json
            .get("ID")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        map_id,
        map_name,
        map_splash_url,
        queue_id,
        queue_name,
        is_ranked: match_json
            .get("IsRanked")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        ally_team_id,
        enemy_team_id,
        ally_side_label: ally_side,
        enemy_side_label: enemy_side,
        phase_state: match_json
            .get("PregameState")
            .and_then(Value::as_str)
            .unwrap_or("character_select_active")
            .to_string(),
        seconds_left,
        captured_at: Instant::now(),
        server_pod_id: pod_id,
        server_city,
        live_score: None,
        allies,
        enemies,
        ally_summary,
        enemy_summary,
        comp_suggestions,
        is_demo: false,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_core_game_view_model(
    match_json: &Value,
    my_puuid: &str,
    queue_hint: Option<(&str, &str, bool)>,
    names: &HashMap<String, (String, String)>,
    parties: &HashMap<String, String>,
    extended: &HashMap<String, ExtendedStats>,
    loadouts: &HashMap<String, Vec<EquippedWeapon>>,
    assets: &AssetIndex,
    extra: &ExtraPlayerSources<'_>,
    swap_sides: bool,
) -> MatchViewModel {
    let all_raw = match_json
        .get("Players")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let players: Vec<Value> = all_raw
        .iter()
        .filter(|p| !p.get("IsCoach").and_then(Value::as_bool).unwrap_or(false))
        .cloned()
        .collect();

    let my_team_id = players
        .iter()
        .find(|p| p.get("Subject").and_then(Value::as_str) == Some(my_puuid))
        .and_then(|p| p.get("TeamID").and_then(Value::as_str))
        .map(str::to_string);

    let mut ally_players = Vec::new();
    let mut enemy_players = Vec::new();
    let mut enemy_team_id: Option<String> = None;
    for p in &players {
        let tid = p.get("TeamID").and_then(Value::as_str);
        if my_team_id.as_deref().is_some() && tid == my_team_id.as_deref() {
            ally_players.push(p.clone());
        } else {
            if enemy_team_id.is_none() {
                enemy_team_id = tid.map(str::to_string);
            }
            enemy_players.push(p.clone());
        }
    }
    if enemy_team_id.is_none() {
        enemy_team_id = match my_team_id.as_deref() {
            Some("Blue") => Some("Red".to_string()),
            Some("Red") => Some("Blue".to_string()),
            _ => None,
        };
    }

    let letters = assign_party_letters(&players, parties);
    let (allies, ally_summary) = build_team_rows(
        &ally_players,
        my_puuid,
        names,
        parties,
        &letters,
        extended,
        loadouts,
        assets,
        extra,
        true,
    );
    let (enemies, enemy_summary) = build_team_rows(
        &enemy_players,
        my_puuid,
        names,
        parties,
        &letters,
        extended,
        loadouts,
        assets,
        extra,
        true,
    );

    let map_id = match_json
        .get("MapID")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let map_asset = assets.maps.get(&map_id);
    let map_name = map_asset
        .map(|m| m.name.clone())
        .unwrap_or_else(|| resolve_map_fallback(&map_id));
    let map_splash_url = map_asset.and_then(|m| m.splash_url.clone());

    let mode_id = match_json
        .get("ModeID")
        .and_then(Value::as_str)
        .unwrap_or("");
    let provisioning = match_json
        .get("ProvisioningFlow")
        .and_then(Value::as_str)
        .unwrap_or("");
    let map_lower = map_id.to_ascii_lowercase();
    let (queue_id, queue_name, is_ranked) = if provisioning.eq_ignore_ascii_case("ShootingRange")
        || mode_id.contains("ShootingRange")
        || map_lower.contains("poveglia")
        || map_lower.contains("/range")
    {
        ("range".to_string(), "The Range".to_string(), false)
    } else if provisioning == "CustomGame" {
        let inferred_qid = if mode_id.contains("Deathmatch") {
            "deathmatch"
        } else if mode_id.contains("HURM") {
            "hurm"
        } else if mode_id.contains("Swiftplay") {
            "swiftplay"
        } else {
            "custom"
        };
        (inferred_qid.to_string(), "Custom".to_string(), false)
    } else if mode_id.contains("Deathmatch") {
        ("deathmatch".to_string(), "Deathmatch".to_string(), false)
    } else if mode_id.contains("HURM") {
        ("hurm".to_string(), "Team Deathmatch".to_string(), false)
    } else if mode_id.contains("GGTeam") {
        ("ggteam".to_string(), "Escalation".to_string(), false)
    } else if mode_id.contains("Snowball") {
        ("snowball".to_string(), "Snowball Fight".to_string(), false)
    } else if mode_id.contains("OneForAll") {
        ("onefa".to_string(), "Replication".to_string(), false)
    } else if mode_id.contains("QuickBomb") {
        ("spikerush".to_string(), "Spike Rush".to_string(), false)
    } else if mode_id.contains("Swiftplay") {
        ("swiftplay".to_string(), "Swiftplay".to_string(), false)
    } else if let Some((qid, qname, ranked)) = queue_hint {
        (qid.to_string(), qname.to_string(), ranked)
    } else {
        ("unrated".to_string(), resolve_mode_fallback(mode_id), false)
    };

    let mode_kind = classify_mode_kind(&queue_id, mode_id, provisioning, &map_id);
    if mode_kind == GameModeKind::ShootingRange {
        enemy_team_id = None;
    }

    let pod_id = match_json
        .get("GamePodID")
        .and_then(Value::as_str)
        .map(str::to_string);
    let server_city = parse_game_pod(pod_id.as_deref());
    let (ally_side, enemy_side) = if matches!(
        mode_kind,
        GameModeKind::ShootingRange | GameModeKind::Deathmatch | GameModeKind::TeamSkirmish
    ) || (mode_kind == GameModeKind::CustomSetup && enemy_players.is_empty())
    {
        ("N/A".to_string(), "N/A".to_string())
    } else {
        side_labels_for_match(&queue_id, my_team_id.as_deref(), swap_sides, false)
    };

    let comp_suggestions = if mode_kind == GameModeKind::TacticalBomb {
        crate::meta::compute_smart_comp_suggestions(
            &map_id,
            &allies,
            ally_summary.avg_tier,
            extra.meta,
        )
    } else {
        Vec::new()
    };

    let mut vm = MatchViewModel {
        phase_kind: MatchPhaseKind::LiveMatch,
        mode_kind,
        match_id: match_json
            .get("MatchID")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        map_id,
        map_name,
        map_splash_url,
        queue_id,
        queue_name,
        is_ranked,
        ally_team_id: my_team_id,
        enemy_team_id,
        ally_side_label: ally_side,
        enemy_side_label: enemy_side,
        phase_state: match_json
            .get("State")
            .and_then(Value::as_str)
            .unwrap_or("IN_PROGRESS")
            .to_string(),
        seconds_left: None,
        captured_at: Instant::now(),
        server_pod_id: pod_id,
        server_city,
        live_score: None,
        allies,
        enemies,
        ally_summary,
        enemy_summary,
        comp_suggestions,
        is_demo: false,
    };
    if let Some(pr) = extra.presences {
        apply_live_score_and_halftime(&mut vm, pr, my_puuid, swap_sides);
    }
    vm
}

pub fn parse_competitive_updates(js: &Value, assets: &AssetIndex) -> Vec<RecentMatchView> {
    let mut out = Vec::new();
    let Some(matches) = js.get("Matches").and_then(Value::as_array) else {
        return out;
    };
    for m in matches {
        let Some(match_id) = m.get("MatchID").and_then(Value::as_str) else {
            continue;
        };
        let map_id = m
            .get("MapID")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let map_name = assets
            .maps
            .get(&map_id)
            .map(|x| x.name.clone())
            .unwrap_or_else(|| resolve_map_fallback(&map_id));
        let tier_after = m
            .get("TierAfterUpdate")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;
        let rr_after = m
            .get("RankedRatingAfterUpdate")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let rr_delta = m
            .get("RankedRatingEarned")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let perf_bonus = m
            .get("RankedRatingPerformanceBonus")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32;
        let movement = m
            .get("CompetitiveMovement")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let start_time_ms = m
            .get("MatchStartTime")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let won = if rr_delta > 0 {
            Some(true)
        } else if rr_delta < 0 {
            Some(false)
        } else {
            None
        };
        out.push(RecentMatchView {
            match_id: match_id.to_string(),
            map_id,
            map_name,
            queue_name: "Competitive".to_string(),
            agent_id: None,
            agent_name: None,
            tier_after,
            rank_after: rank_name(tier_after),
            rr_after,
            rr_delta,
            perf_bonus,
            movement,
            score_text: None,
            kda_text: None,
            kills: None,
            deaths: None,
            assists: None,
            acs: None,
            hs_pct: None,
            won,
            start_time_ms,
            scoreboard: None,
        });
    }
    out
}

pub fn enrich_recent_matches_with_details(
    matches: &mut [RecentMatchView],
    my_puuid: &str,
    details_by_id: &HashMap<String, Value>,
    assets: &AssetIndex,
) {
    for rm in matches {
        let Some(det) = details_by_id.get(&rm.match_id) else {
            continue;
        };
        let Some(players) = det.get("players").and_then(Value::as_array) else {
            continue;
        };
        let Some(me) = players
            .iter()
            .find(|p| p.get("subject").and_then(Value::as_str) == Some(my_puuid))
        else {
            continue;
        };

        let map_id = det
            .get("matchInfo")
            .and_then(|mi| mi.get("mapId"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| rm.map_id.clone());
        let map_asset = assets.maps.get(&map_id);
        let my_team_id = me.get("teamId").and_then(Value::as_str).unwrap_or("");

        let mut p_team: HashMap<&str, &str> = HashMap::new();
        let mut p_name: HashMap<&str, String> = HashMap::new();
        let mut p_agent: HashMap<&str, Option<String>> = HashMap::new();
        for p in players {
            let Some(subj) = p.get("subject").and_then(Value::as_str) else {
                continue;
            };
            let tid = p.get("teamId").and_then(Value::as_str).unwrap_or("");
            let cid = p
                .get("characterId")
                .and_then(Value::as_str)
                .map(|c| c.to_ascii_lowercase())
                .filter(|c| !c.is_empty());
            let ag_fb = cid.as_deref().and_then(|id| {
                assets
                    .agents
                    .get(id)
                    .map(|a| a.name.as_str())
                    .or_else(|| fallback_agent_name(id))
            });
            let nm = p
                .get("gameName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(ag_fb)
                .unwrap_or("Player")
                .to_string();
            p_team.insert(subj, tid);
            p_name.insert(subj, nm);
            p_agent.insert(subj, cid);
        }

        let mut damage_hits: HashMap<String, (u32, u32)> = HashMap::new();
        let mut damage_total: HashMap<String, u32> = HashMap::new();
        let mut first_bloods: HashMap<String, u32> = HashMap::new();
        let mut kast_rounds: HashMap<String, u32> = HashMap::new();
        let mut multikills: HashMap<String, u32> = HashMap::new();
        let mut best_multikill: HashMap<String, u8> = HashMap::new();
        let mut clutches: HashMap<String, u32> = HashMap::new();
        let mut round_views: Vec<RoundDetailView> = Vec::new();
        let mut kill_pins: Vec<KillPinView> = Vec::new();

        let classify_buy = |team_val: u32, count: u32| -> String {
            if count == 0 {
                return "—".to_string();
            }
            let avg = team_val / count;
            if avg < 1300 {
                "ECO".to_string()
            } else if avg < 2800 {
                "HALF".to_string()
            } else if avg < 3800 {
                "FORCE".to_string()
            } else {
                "FULL".to_string()
            }
        };

        let short_result_code = |raw: &str| -> String {
            let low = raw.to_ascii_lowercase();
            if low.contains("elim") {
                "ELIM".to_string()
            } else if low.contains("deton") {
                "DETONATED".to_string()
            } else if low.contains("defus") {
                "DEFUSED".to_string()
            } else if low.contains("time") {
                "TIME".to_string()
            } else if raw.is_empty() {
                "WIN".to_string()
            } else {
                raw.to_ascii_uppercase()
            }
        };

        let rounds_arr = det.get("roundResults").and_then(Value::as_array);
        if let Some(rounds) = rounds_arr {
            for (r_idx, round) in rounds.iter().enumerate() {
                let round_num = round
                    .get("roundNum")
                    .and_then(Value::as_u64)
                    .unwrap_or(r_idx as u64) as u32
                    + 1;
                let winning_team = round.get("winningTeam").and_then(Value::as_str).unwrap_or("");
                let ally_won = !my_team_id.is_empty() && winning_team == my_team_id;
                let result_code = short_result_code(
                    round
                        .get("roundResultCode")
                        .and_then(Value::as_str)
                        .or_else(|| round.get("roundResult").and_then(Value::as_str))
                        .unwrap_or(""),
                );
                let plant_site = round
                    .get("plantSite")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);

                let Some(pstats) = round.get("playerStats").and_then(Value::as_array) else {
                    continue;
                };

                #[derive(Clone)]
                struct RawKill<'a> {
                    rt: u64,
                    killer: &'a str,
                    victim: &'a str,
                    assistants: Vec<&'a str>,
                    weapon_name: String,
                    killer_uv: Option<[f32; 2]>,
                    victim_uv: Option<[f32; 2]>,
                }

                let mut round_kills: Vec<RawKill<'_>> = Vec::new();
                let mut kills_in_round: HashMap<String, u32> = HashMap::new();
                let mut assists_in_round: HashSet<String> = HashSet::new();
                let mut killed_by: HashMap<String, (u64, String)> = HashMap::new();
                let mut ally_val_sum = 0u32;
                let mut ally_val_cnt = 0u32;
                let mut enemy_val_sum = 0u32;
                let mut enemy_val_cnt = 0u32;
                let mut my_weapon_name: Option<String> = None;
                let mut my_weapon_icon_url: Option<String> = None;

                for ps in pstats {
                    let subj = ps.get("subject").and_then(Value::as_str).unwrap_or("");
                    let subj_team = p_team.get(subj).copied().unwrap_or("");
                    if let Some(econ) = ps.get("economy") {
                        if let Some(lv) = econ.get("loadoutValue").and_then(Value::as_u64) {
                            if !my_team_id.is_empty() && subj_team == my_team_id {
                                ally_val_sum += lv as u32;
                                ally_val_cnt += 1;
                            } else if !subj_team.is_empty() {
                                enemy_val_sum += lv as u32;
                                enemy_val_cnt += 1;
                            }
                        }
                        if subj == my_puuid
                            && let Some(wid) = econ.get("weapon").and_then(Value::as_str)
                            && !wid.is_empty()
                            && let Some(wmeta) = assets.weapons.weapons.get(&wid.to_ascii_lowercase())
                        {
                            my_weapon_name = Some(wmeta.name.clone());
                            my_weapon_icon_url = wmeta.default_icon_url.clone();
                        }
                    }

                    if let Some(dmg_arr) = ps.get("damage").and_then(Value::as_array) {
                        for d in dmg_arr {
                            let dmg_val = d.get("damage").and_then(Value::as_u64).unwrap_or(0) as u32;
                            *damage_total.entry(subj.to_string()).or_insert(0) += dmg_val;
                            let hs = d.get("headshots").and_then(Value::as_u64).unwrap_or(0) as u32;
                            let bs = d.get("bodyshots").and_then(Value::as_u64).unwrap_or(0) as u32;
                            let ls = d.get("legshots").and_then(Value::as_u64).unwrap_or(0) as u32;
                            let entry = damage_hits.entry(subj.to_string()).or_insert((0, 0));
                            entry.0 += hs;
                            entry.1 += hs + bs + ls;
                        }
                    }

                    if let Some(kills_arr) = ps.get("kills").and_then(Value::as_array) {
                        for k in kills_arr {
                            let killer = k.get("killer").and_then(Value::as_str).unwrap_or(subj);
                            let victim = k.get("victim").and_then(Value::as_str).unwrap_or("");
                            if killer.is_empty() {
                                continue;
                            }
                            let rt = k.get("roundTime").and_then(Value::as_u64).unwrap_or(0);
                            *kills_in_round.entry(killer.to_string()).or_insert(0) += 1;
                            let mut assts = Vec::new();
                            if let Some(a_arr) = k.get("assistants").and_then(Value::as_array) {
                                for a in a_arr {
                                    if let Some(ap) = a.as_str() {
                                        assts.push(ap);
                                        assists_in_round.insert(ap.to_string());
                                    }
                                }
                            }
                            if !victim.is_empty() {
                                killed_by.insert(victim.to_string(), (rt, killer.to_string()));
                            }
                            let fin = k.get("finishingDamage");
                            let dmg_item = fin
                                .and_then(|f| f.get("damageItem"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let dmg_type = fin
                                .and_then(|f| f.get("damageType"))
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let weapon_name = assets
                                .weapons
                                .weapons
                                .get(&dmg_item.to_ascii_lowercase())
                                .map(|w| w.name.clone())
                                .or_else(|| (!dmg_type.is_empty()).then(|| dmg_type.to_string()))
                                .unwrap_or_else(|| "Weapon".to_string());

                            let victim_uv = map_asset.and_then(|ma| {
                                let loc = k.get("victimLocation")?;
                                let x = loc.get("x").and_then(Value::as_f64)?;
                                let y = loc.get("y").and_then(Value::as_f64)?;
                                ma.world_to_uv(x, y)
                            });
                            let killer_uv = map_asset.and_then(|ma| {
                                let locs = k.get("playerLocations").and_then(Value::as_array)?;
                                let pl = locs.iter().find(|pl| {
                                    pl.get("subject").and_then(Value::as_str) == Some(killer)
                                })?;
                                let loc = pl.get("location")?;
                                let x = loc.get("x").and_then(Value::as_f64)?;
                                let y = loc.get("y").and_then(Value::as_f64)?;
                                ma.world_to_uv(x, y)
                            });

                            round_kills.push(RawKill {
                                rt,
                                killer,
                                victim,
                                assistants: assts,
                                weapon_name,
                                killer_uv,
                                victim_uv,
                            });
                        }
                    }
                }

                round_kills.sort_by_key(|rk| rk.rt);
                if let Some(fb) = round_kills.first() {
                    *first_bloods.entry(fb.killer.to_string()).or_insert(0) += 1;
                }
                for (k_idx, rk) in round_kills.iter().enumerate() {
                    let _ = &rk.assistants;
                    if let Some(vuv) = rk.victim_uv {
                        let kt = p_team.get(rk.killer).copied().unwrap_or("");
                        let vt = p_team.get(rk.victim).copied().unwrap_or("");
                        let fallback_nm = p_name
                            .get(rk.killer)
                            .map(String::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Player");
                        let victim_fallback = p_name
                            .get(rk.victim)
                            .map(String::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("Player");
                        let victim_callout = map_asset.and_then(|ma| ma.resolve_nearest_callout(vuv));
                        let killer_callout = map_asset.and_then(|ma| {
                            rk.killer_uv.and_then(|kuv| ma.resolve_nearest_callout(kuv))
                        });
                        kill_pins.push(KillPinView {
                            round_num,
                            killer_puuid: rk.killer.to_string(),
                            killer_name: fallback_nm.to_string(),
                            killer_is_ally: !my_team_id.is_empty() && kt == my_team_id,
                            killer_is_me: rk.killer == my_puuid,
                            killer_agent_id: p_agent.get(rk.killer).cloned().flatten(),
                            victim_puuid: rk.victim.to_string(),
                            victim_name: victim_fallback.to_string(),
                            victim_is_ally: !my_team_id.is_empty() && vt == my_team_id,
                            victim_is_me: rk.victim == my_puuid,
                            killer_uv: rk.killer_uv,
                            victim_uv: vuv,
                            killer_callout,
                            victim_callout,
                            round_time_secs: Some((rk.rt / 1000) as u32),
                            weapon_name: rk.weapon_name.clone(),
                            is_first_blood: k_idx == 0,
                        });
                    }
                }

                // KAST & Multikills per participant
                for &subj in p_team.keys() {
                    let k_cnt = kills_in_round.get(subj).copied().unwrap_or(0);
                    if k_cnt >= 3 {
                        *multikills.entry(subj.to_string()).or_insert(0) += 1;
                        let best = best_multikill.entry(subj.to_string()).or_insert(0);
                        *best = (*best).max(k_cnt.min(255) as u8);
                    }
                    let traded = killed_by.get(subj).is_some_and(|(death_t, killer)| {
                        round_kills.iter().any(|rk| {
                            rk.victim == killer.as_str()
                                && rk.rt >= *death_t
                                && rk.rt - *death_t <= 5000
                        })
                    });
                    if k_cnt > 0
                        || assists_in_round.contains(subj)
                        || !killed_by.contains_key(subj)
                        || traded
                    {
                        *kast_rounds.entry(subj.to_string()).or_insert(0) += 1;
                    }
                }

                // Clutches: sole surviving winner left alive vs >= 1 enemy in a won round.
                if !winning_team.is_empty() {
                    let mut win_alive: HashSet<&str> = p_team
                        .iter()
                        .filter(|&(_, &t)| t == winning_team)
                        .map(|(&s, _)| s)
                        .collect();
                    let mut lose_alive: HashSet<&str> = p_team
                        .iter()
                        .filter(|&(_, &t)| !t.is_empty() && t != winning_team)
                        .map(|(&s, _)| s)
                        .collect();
                    let mut sole_clutcher: Option<String> = None;
                    if win_alive.len() == 1 && !lose_alive.is_empty() {
                        sole_clutcher = win_alive.iter().next().map(|s| (*s).to_string());
                    }
                    for rk in &round_kills {
                        win_alive.remove(rk.victim);
                        lose_alive.remove(rk.victim);
                        if sole_clutcher.is_none() && win_alive.len() == 1 && !lose_alive.is_empty() {
                            sole_clutcher = win_alive.iter().next().map(|s| (*s).to_string());
                        }
                    }
                    if let Some(cl) = sole_clutcher {
                        *clutches.entry(cl).or_insert(0) += 1;
                    }
                }

                round_views.push(RoundDetailView {
                    round_num,
                    ally_won,
                    result_code,
                    plant_site,
                    ally_buy_tier: classify_buy(ally_val_sum, ally_val_cnt),
                    enemy_buy_tier: classify_buy(enemy_val_sum, enemy_val_cnt),
                    ally_loadout_val: ally_val_sum,
                    enemy_loadout_val: enemy_val_sum,
                    my_kills: kills_in_round.get(my_puuid).copied().unwrap_or(0),
                    my_died: killed_by.contains_key(my_puuid),
                    my_weapon_name,
                    my_weapon_icon_url,
                });
            }
        }

        if let Some(cid) = me.get("characterId").and_then(Value::as_str)
            && !cid.is_empty()
        {
            let cid_lower = cid.to_ascii_lowercase();
            rm.agent_name = assets
                .agents
                .get(&cid_lower)
                .map(|a| a.name.clone())
                .or_else(|| fallback_agent_name(&cid_lower).map(str::to_string));
            rm.agent_id = Some(cid_lower);
        }

        let fallback_rounds = rounds_arr.map(|r| r.len() as u64).unwrap_or(1).max(1);
        if let Some(stats) = me.get("stats") {
            let k = stats.get("kills").and_then(Value::as_u64).unwrap_or(0) as u32;
            let d = stats.get("deaths").and_then(Value::as_u64).unwrap_or(0) as u32;
            let a = stats.get("assists").and_then(Value::as_u64).unwrap_or(0) as u32;
            let score = stats.get("score").and_then(Value::as_u64).unwrap_or(0);
            let rp = stats
                .get("roundsPlayed")
                .and_then(Value::as_u64)
                .filter(|&r| r > 0)
                .unwrap_or(fallback_rounds);
            rm.kda_text = Some(format!("{k} / {d} / {a}"));
            rm.kills = Some(k);
            rm.deaths = Some(d);
            rm.assists = Some(a);
            if score > 0 {
                rm.acs = Some(((score as f64) / (rp as f64)).round() as u32);
            }
        }
        if let Some(&(hs, total_hits)) = damage_hits.get(my_puuid)
            && total_hits > 0
        {
            rm.hs_pct = Some(((hs as f64 * 100.0) / total_hits as f64).round() as u32);
        }

        let my_team_id = me.get("teamId").and_then(Value::as_str).unwrap_or("");
        let (mut ally_rounds, mut enemy_rounds) = (0i32, 0i32);
        if let Some(teams) = det.get("teams").and_then(Value::as_array)
            && let Some(my_team) = teams
                .iter()
                .find(|t| t.get("teamId").and_then(Value::as_str) == Some(my_team_id))
        {
            let my_r = my_team.get("roundsWon").and_then(Value::as_u64).unwrap_or(0) as i32;
            let other_r = teams
                .iter()
                .find(|t| t.get("teamId").and_then(Value::as_str) != Some(my_team_id))
                .and_then(|t| t.get("roundsWon").and_then(Value::as_u64))
                .unwrap_or(0) as i32;
            ally_rounds = my_r;
            enemy_rounds = other_r;
            rm.score_text = Some(format!("{my_r} - {other_r}"));
            if let Some(won) = my_team.get("won").and_then(Value::as_bool) {
                rm.won = Some(won);
            }
        }

        let mut allies_sb = Vec::new();
        let mut enemies_sb = Vec::new();
        let round_count = rounds_arr.map(|r| r.len() as u64).unwrap_or(0).max(fallback_rounds);
        for p in players {
            let subj = p.get("subject").and_then(Value::as_str).unwrap_or("");
            if subj.is_empty() {
                continue;
            }
            let tid = p.get("teamId").and_then(Value::as_str).unwrap_or("");
            let cid = p
                .get("characterId")
                .and_then(Value::as_str)
                .map(|c| c.to_ascii_lowercase())
                .filter(|c| !c.is_empty());
            let agent_name = cid.as_deref().and_then(|id| {
                assets
                    .agents
                    .get(id)
                    .map(|a| a.name.clone())
                    .or_else(|| fallback_agent_name(id).map(str::to_string))
            });
            let rank_tier = p
                .get("competitiveTier")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;
            let pstats = p.get("stats").unwrap_or(&Value::Null);
            let k = pstats.get("kills").and_then(Value::as_u64).unwrap_or(0) as u32;
            let d = pstats.get("deaths").and_then(Value::as_u64).unwrap_or(0) as u32;
            let a = pstats.get("assists").and_then(Value::as_u64).unwrap_or(0) as u32;
            let score = pstats.get("score").and_then(Value::as_u64).unwrap_or(0);
            let rp = pstats
                .get("roundsPlayed")
                .and_then(Value::as_u64)
                .filter(|&r| r > 0)
                .unwrap_or(round_count);
            let acs = ((score as f64) / (rp as f64)).round() as u32;
            let hs_pct = damage_hits
                .get(subj)
                .filter(|(_, tot)| *tot > 0)
                .map(|(hs, tot)| ((*hs as f64 * 100.0) / *tot as f64).round() as u32)
                .unwrap_or(0);
            let adr = ((damage_total.get(subj).copied().unwrap_or(0) as f64) / (rp as f64)).round() as u32;
            let kast_pct = ((kast_rounds.get(subj).copied().unwrap_or(0) as f64 * 100.0) / (rp as f64))
                .round()
                .clamp(0.0, 100.0) as u32;

            let row = PostMatchPlayerStat {
                puuid: subj.to_string(),
                is_me: subj == my_puuid,
                name: p
                    .get("gameName")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .or(agent_name.as_deref())
                    .unwrap_or("Player")
                    .to_string(),
                tag: p
                    .get("tagLine")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                team_id: tid.to_string(),
                agent_id: cid,
                agent_name,
                rank_tier,
                rank_name: rank_name(rank_tier),
                rank_color_hex: assets.tiers.get(&rank_tier).and_then(|t| t.color.clone()),
                acs,
                kills: k,
                deaths: d,
                assists: a,
                hs_pct,
                first_bloods: first_bloods.get(subj).copied().unwrap_or(0),
                adr,
                kast_pct,
                multikills: multikills.get(subj).copied().unwrap_or(0),
                best_multikill: best_multikill.get(subj).copied().unwrap_or(0),
                clutches: clutches.get(subj).copied().unwrap_or(0),
            };
            if tid == my_team_id {
                allies_sb.push(row);
            } else {
                enemies_sb.push(row);
            }
        }
        let sort_sb = |list: &mut Vec<PostMatchPlayerStat>| {
            list.sort_by(|a, b| b.acs.cmp(&a.acs).then_with(|| b.kills.cmp(&a.kills)));
        };
        sort_sb(&mut allies_sb);
        sort_sb(&mut enemies_sb);
        if !allies_sb.is_empty() || !enemies_sb.is_empty() {
            rm.scoreboard = Some(PostMatchScoreboard {
                ally_rounds,
                enemy_rounds,
                allies: allies_sb,
                enemies: enemies_sb,
                rounds: round_views,
                kill_pins,
            });
        }
    }
}

pub fn compute_career_form(matches: &[RecentMatchView]) -> Option<CareerFormSummary> {
    let recent_wins: Vec<bool> = matches.iter().filter_map(|m| m.won).take(10).collect();
    let mut sum_k: u32 = 0;
    let mut sum_d: u32 = 0;
    let mut kd_samples = 0u32;
    let mut sum_acs: u64 = 0;
    let mut acs_samples = 0u32;
    let mut sum_hs: u64 = 0;
    let mut hs_samples = 0u32;

    for m in matches.iter().take(10) {
        if let (Some(k), Some(d)) = (m.kills, m.deaths) {
            sum_k += k;
            sum_d += d;
            kd_samples += 1;
        }
        if let Some(acs) = m.acs {
            sum_acs += u64::from(acs);
            acs_samples += 1;
        }
        if let Some(hs) = m.hs_pct {
            sum_hs += u64::from(hs);
            hs_samples += 1;
        }
    }

    if recent_wins.is_empty() && kd_samples == 0 && acs_samples == 0 {
        return None;
    }

    let streak_is_win = recent_wins.first().copied().unwrap_or(true);
    let streak_count = recent_wins
        .iter()
        .take_while(|&&w| w == streak_is_win)
        .count() as u32;

    Some(CareerFormSummary {
        streak_count,
        streak_is_win,
        recent_wins,
        avg_kd: if kd_samples > 0 {
            sum_k as f32 / sum_d.max(1) as f32
        } else {
            0.0
        },
        avg_acs: if acs_samples > 0 {
            (sum_acs / u64::from(acs_samples)) as u32
        } else {
            0
        },
        avg_hs_pct: if hs_samples > 0 {
            sum_hs as f32 / hs_samples as f32
        } else {
            0.0
        },
    })
}

pub fn compute_session_and_mastery(
    matches: &[RecentMatchView],
) -> (Option<SessionSummaryView>, Vec<AgentMasteryView>) {
    if matches.is_empty() {
        return (None, Vec::new());
    }
    const SESSION_GAP_MS: u64 = 6 * 3600 * 1000;
    let anchor_ts = matches.first().map(|m| m.start_time_ms).unwrap_or(0);
    let mut sess = SessionSummaryView::default();
    let mut sess_acs_sum = 0u64;
    let mut sess_acs_cnt = 0u32;

    for (idx, m) in matches.iter().enumerate() {
        let in_session = if anchor_ts > 0 && m.start_time_ms > 0 {
            anchor_ts.saturating_sub(m.start_time_ms) <= SESSION_GAP_MS
        } else {
            idx < 5
        };
        if !in_session {
            break;
        }
        sess.matches += 1;
        if m.won == Some(true) {
            sess.wins += 1;
        } else if m.won == Some(false) {
            sess.losses += 1;
        }
        sess.net_rr += m.rr_delta;
        if let Some(acs) = m.acs {
            sess_acs_sum += u64::from(acs);
            sess_acs_cnt += 1;
        }
    }
    if sess_acs_cnt > 0 {
        sess.avg_acs = (sess_acs_sum / u64::from(sess_acs_cnt)) as u32;
    }

    struct Acc {
        agent_name: String,
        games: u32,
        wins: u32,
        acs_sum: u64,
        acs_cnt: u32,
        kills: u32,
        deaths: u32,
    }
    let mut by_agent: HashMap<String, Acc> = HashMap::new();
    for m in matches {
        let Some(ref aid) = m.agent_id else {
            continue;
        };
        let aname = m.agent_name.clone().unwrap_or_else(|| "Agent".into());
        let entry = by_agent.entry(aid.clone()).or_insert_with(|| Acc {
            agent_name: aname,
            games: 0,
            wins: 0,
            acs_sum: 0,
            acs_cnt: 0,
            kills: 0,
            deaths: 0,
        });
        entry.games += 1;
        if m.won == Some(true) {
            entry.wins += 1;
        }
        if let Some(acs) = m.acs {
            entry.acs_sum += u64::from(acs);
            entry.acs_cnt += 1;
        }
        if let (Some(k), Some(d)) = (m.kills, m.deaths) {
            entry.kills += k;
            entry.deaths += d;
        }
    }
    let mut top_agents: Vec<AgentMasteryView> = by_agent
        .into_iter()
        .map(|(agent_id, a)| AgentMasteryView {
            agent_id,
            agent_name: a.agent_name,
            games: a.games,
            wins: a.wins,
            avg_acs: if a.acs_cnt > 0 {
                (a.acs_sum / u64::from(a.acs_cnt)) as u32
            } else {
                0
            },
            avg_kd: a.kills as f32 / a.deaths.max(1) as f32,
        })
        .collect();
    top_agents.sort_by(|a, b| b.games.cmp(&a.games).then_with(|| b.avg_acs.cmp(&a.avg_acs)));
    top_agents.truncate(4);

    ((sess.matches > 0).then_some(sess), top_agents)
}

pub fn parse_party_pings(party_js: &Value, my_puuid: &str) -> Vec<ServerPingView> {
    let Some(members) = party_js.get("Members").and_then(Value::as_array) else {
        return Vec::new();
    };
    let member = members
        .iter()
        .find(|m| m.get("Subject").and_then(Value::as_str) == Some(my_puuid))
        .or_else(|| members.iter().find(|m| m.get("Pings").is_some()));
    let Some(pings_arr) = member.and_then(|m| m.get("Pings")).and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut raw: Vec<ServerPingView> = Vec::new();
    for p in pings_arr {
        let Some(pod_id) = p.get("GamePodID").and_then(Value::as_str) else {
            continue;
        };
        let Some(ms) = p.get("Ping").and_then(Value::as_u64) else {
            continue;
        };
        if ms == 0 || ms >= 999 {
            continue;
        }
        let city = parse_game_pod(Some(pod_id)).unwrap_or_else(|| pod_id.to_string());
        raw.push(ServerPingView {
            pod_id: pod_id.to_string(),
            city,
            ping_ms: ms as u32,
        });
    }
    raw.sort_by_key(|p| p.ping_ms);

    let mut seen_cities = HashSet::new();
    let mut out = Vec::new();
    for item in raw {
        if seen_cities.insert(item.city.to_ascii_lowercase()) {
            out.push(item);
            if out.len() >= 5 {
                break;
            }
        }
    }
    out
}

pub fn parse_wallet(wallet_js: &Value, assets: &AssetIndex) -> Option<WalletBalanceView> {
    let balances = wallet_js.get("Balances").and_then(Value::as_object)?;
    let find_amt = |uuid: &str| -> u32 {
        balances
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(uuid))
            .and_then(|(_, v)| v.as_u64())
            .unwrap_or(0) as u32
    };
    Some(WalletBalanceView {
        vp: find_amt(CURRENCY_VP),
        vp_icon_url: assets
            .currencies
            .get(CURRENCY_VP)
            .and_then(|c| c.icon_url.clone()),
        radianite: find_amt(CURRENCY_RADIANITE),
        rp_icon_url: assets
            .currencies
            .get(CURRENCY_RADIANITE)
            .and_then(|c| c.icon_url.clone()),
        kingdom_credits: find_amt(CURRENCY_KINGDOM_CREDITS),
        kc_icon_url: assets
            .currencies
            .get(CURRENCY_KINGDOM_CREDITS)
            .and_then(|c| c.icon_url.clone()),
    })
}

#[derive(Debug, Clone, Default)]
pub struct ParsedStorefront {
    pub daily: Vec<DailyOfferView>,
    pub daily_remaining_secs: Option<u64>,
    pub night_market: Vec<NightMarketOfferView>,
    pub night_market_remaining_secs: Option<u64>,
}

fn resolve_skin_meta<'a>(
    offer_id_raw: &str,
    assets: &'a AssetIndex,
) -> (String, Option<&'a crate::assets::SkinMeta>, String, String, Option<String>, (Option<String>, Option<String>)) {
    let oid = offer_id_raw.to_ascii_lowercase();
    let skin = assets
        .weapons
        .skins
        .get(&oid)
        .or_else(|| {
            assets
                .weapons
                .level_to_skin
                .get(&oid)
                .and_then(|sid| assets.weapons.skins.get(sid))
        })
        .or_else(|| {
            assets
                .weapons
                .chroma_to_skin
                .get(&oid)
                .and_then(|cl| assets.weapons.skins.get(&cl.skin_uuid))
        });
    let weapon_name = skin
        .and_then(|s| assets.weapons.weapons.get(&s.weapon_uuid))
        .map(|w| w.name.clone())
        .unwrap_or_else(|| "Weapon".to_string());
    let skin_name = skin
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Unknown Skin".to_string());
    let icon_url = skin.and_then(|s| s.icon_url.clone());
    let rarity = skin
        .and_then(|s| s.content_tier_uuid.as_deref())
        .and_then(|ct| assets.content_tiers.get(ct))
        .map(|ct| (Some(ct.dev_name.clone()), ct.highlight_color.clone()))
        .unwrap_or((None, None));
    (oid, skin, weapon_name, skin_name, icon_url, rarity)
}

fn extract_vp_cost(cost_obj: Option<&Value>) -> u32 {
    cost_obj
        .and_then(Value::as_object)
        .and_then(|c| {
            c.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(CURRENCY_VP))
                .and_then(|(_, v)| v.as_u64())
        })
        .unwrap_or(0) as u32
}

pub fn parse_storefront_full(store_js: &Value, assets: &AssetIndex) -> ParsedStorefront {
    let mut out = ParsedStorefront::default();

    if let Some(panel) = store_js.get("SkinsPanelLayout") {
        out.daily_remaining_secs = panel
            .get("SingleItemOffersRemainingDurationInSeconds")
            .and_then(Value::as_u64);
        let push_daily = |oid_raw: &str, vp_cost: u32, dest: &mut Vec<DailyOfferView>| {
            let (oid, skin, weapon_name, skin_name, icon_url, (rarity_name, rarity_color_hex)) =
                resolve_skin_meta(oid_raw, assets);
            dest.push(DailyOfferView {
                offer_id: oid,
                weapon_name,
                skin_name,
                skin_uuid: skin.map(|s| s.uuid.clone()),
                icon_url,
                vp_cost,
                rarity_name,
                rarity_color_hex,
            });
        };
        if let Some(detailed) = panel.get("SingleItemStoreOffers").and_then(Value::as_array) {
            for item in detailed {
                let oid = item
                    .get("OfferID")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        item.get("Rewards")
                            .and_then(Value::as_array)
                            .and_then(|r| r.first())
                            .and_then(|r0| r0.get("ItemID"))
                            .and_then(Value::as_str)
                    });
                if let Some(oid) = oid {
                    push_daily(oid, extract_vp_cost(item.get("Cost")), &mut out.daily);
                }
            }
        } else if let Some(ids) = panel.get("SingleItemOffers").and_then(Value::as_array) {
            for id in ids {
                if let Some(oid) = id.as_str() {
                    push_daily(oid, 0, &mut out.daily);
                }
            }
        }
    }

    if let Some(bonus) = store_js.get("BonusStore") {
        out.night_market_remaining_secs = bonus
            .get("BonusStoreRemainingDurationInSeconds")
            .and_then(Value::as_u64);
        if let Some(offers) = bonus.get("BonusStoreOffers").and_then(Value::as_array) {
            for item in offers {
                let offer = item.get("Offer").unwrap_or(&Value::Null);
                let oid = offer
                    .get("OfferID")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        offer
                            .get("Rewards")
                            .and_then(Value::as_array)
                            .and_then(|r| r.first())
                            .and_then(|r0| r0.get("ItemID"))
                            .and_then(Value::as_str)
                    });
                let Some(oid) = oid else {
                    continue;
                };
                let (oid_low, skin, weapon_name, skin_name, icon_url, (rarity_name, rarity_color_hex)) =
                    resolve_skin_meta(oid, assets);
                let base_vp = extract_vp_cost(offer.get("Cost"));
                let discount_pct = item
                    .get("DiscountPercent")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32;
                let discount_vp = extract_vp_cost(item.get("DiscountCosts"));
                out.night_market.push(NightMarketOfferView {
                    offer_id: oid_low,
                    weapon_name,
                    skin_name,
                    skin_uuid: skin.map(|s| s.uuid.clone()),
                    icon_url,
                    base_vp,
                    discount_pct,
                    discount_vp: if discount_vp > 0 { discount_vp } else { base_vp },
                    rarity_name,
                    rarity_color_hex,
                });
            }
        }
    }

    out
}

#[cfg(test)]
pub fn parse_storefront(
    store_js: &Value,
    assets: &AssetIndex,
) -> (Vec<DailyOfferView>, Option<u64>) {
    let parsed = parse_storefront_full(store_js, assets);
    (parsed.daily, parsed.daily_remaining_secs)
}

pub fn parse_party_members(
    party_js: &Value,
    my_puuid: &str,
    names: &HashMap<String, (String, String)>,
) -> (String, String, Vec<PartyMemberView>) {
    let state = party_js
        .get("State")
        .and_then(Value::as_str)
        .unwrap_or("IN_PARTY")
        .to_string();
    let queue_id = party_js
        .get("MatchmakingData")
        .and_then(|mm| mm.get("QueueID"))
        .and_then(Value::as_str)
        .unwrap_or("competitive");
    let queue_name = resolve_queue(queue_id);

    let mut members = Vec::new();
    if let Some(arr) = party_js.get("Members").and_then(Value::as_array) {
        for m in arr {
            let Some(puuid) = m.get("Subject").and_then(Value::as_str) else {
                continue;
            };
            let tier = m
                .get("CompetitiveTier")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;
            let level = m
                .get("PlayerIdentity")
                .and_then(|i| i.get("AccountLevel"))
                .and_then(Value::as_u64)
                .map(|l| l as u32)
                .filter(|&l| l > 0);
            let nm = names.get(puuid);
            members.push(PartyMemberView {
                puuid: puuid.to_string(),
                name: nm.map(|x| x.0.clone()),
                tag: nm.map(|x| x.1.clone()),
                level,
                rank_tier: tier,
                rank_name: rank_name(tier),
                is_ready: m.get("IsReady").and_then(Value::as_bool).unwrap_or(false),
                is_owner: m.get("IsOwner").and_then(Value::as_bool).unwrap_or(false),
                is_me: puuid == my_puuid,
            });
        }
    }
    (state, queue_name, members)
}

#[allow(clippy::too_many_arguments)]
pub fn build_career_hub(
    my_puuid: &str,
    names: &HashMap<String, (String, String)>,
    my_mmr: Option<&Value>,
    my_henrik_ext: Option<&ExtendedStats>,
    my_account_xp_level: Option<u32>,
    party_js: Option<&Value>,
    comp_updates_js: Option<&Value>,
    match_details: &HashMap<String, Value>,
    presences: &PresenceBundle,
    wallet: Option<WalletBalanceView>,
    daily_store: Vec<DailyOfferView>,
    store_remaining_secs: Option<u64>,
    assets: &AssetIndex,
    last_dodge: Option<DodgeEvent>,
    dodge_history: Vec<DodgeEvent>,
) -> CareerHubView {
    let my_nm = names.get(my_puuid).or_else(|| presences.names.get(my_puuid));
    let active_sid = assets.active_season_id.as_deref();
    let my_ext = merge_extended_stats(
        my_mmr.and_then(|m| summarize_mmr(m, None, active_sid)),
        my_henrik_ext.cloned(),
    );

    let (party_state, party_queue_name, party_members) = if let Some(pjs) = party_js {
        parse_party_members(pjs, my_puuid, names)
    } else {
        ("SOLO / IDLE".to_string(), "Competitive".to_string(), Vec::new())
    };
    let pings = party_js
        .map(|p| parse_party_pings(p, my_puuid))
        .unwrap_or_default();

    let (my_card_wide_url, my_title) = party_js
        .and_then(|p| p.get("Members").and_then(Value::as_array))
        .and_then(|arr| {
            arr.iter()
                .find(|m| m.get("Subject").and_then(Value::as_str) == Some(my_puuid))
        })
        .map(|m| {
            let ident = m.get("PlayerIdentity").unwrap_or(&Value::Null);
            let card = ident
                .get("PlayerCardID")
                .and_then(Value::as_str)
                .map(|s| s.to_ascii_lowercase())
                .and_then(|cid| assets.playercards.get(&cid))
                .and_then(|c| c.wide_art.clone());
            let title = ident
                .get("PlayerTitleID")
                .and_then(Value::as_str)
                .map(|s| s.to_ascii_lowercase())
                .and_then(|tid| assets.playertitles.get(&tid).cloned());
            (card, title)
        })
        .unwrap_or((None, None));

    let mut recent_matches = comp_updates_js
        .map(|js| parse_competitive_updates(js, assets))
        .unwrap_or_default();
    enrich_recent_matches_with_details(&mut recent_matches, my_puuid, match_details, assets);
    let form = compute_career_form(&recent_matches);
    let (session, top_agents) = compute_session_and_mastery(&recent_matches);

    let party_me = party_members.iter().find(|m| m.is_me);
    let my_level = my_account_xp_level
        .or_else(|| party_me.and_then(|m| m.level))
        .or_else(|| presences.levels.get(my_puuid).copied());

    let current_tier = my_mmr
        .and_then(|m| current_tier_from_mmr(m, None, active_sid))
        .or_else(|| my_ext.as_ref().and_then(|e| e.current_tier))
        .or_else(|| party_me.map(|m| m.rank_tier).filter(|&t| t >= 3))
        .or_else(|| presences.tiers.get(my_puuid).copied().filter(|&t| t >= 3))
        .or_else(|| {
            recent_matches
                .first()
                .map(|m| m.tier_after)
                .filter(|&t| t >= 3)
        })
        .unwrap_or(0);
    let current_rank_color_hex = assets.tiers.get(&current_tier).and_then(|t| t.color.clone());

    CareerHubView {
        my_puuid: my_puuid.to_string(),
        my_name: my_nm.map(|x| x.0.clone()),
        my_tag: my_nm.map(|x| x.1.clone()),
        my_level,
        my_card_wide_url,
        my_title,
        current_tier,
        current_rank_name: rank_name(current_tier),
        current_rank_color_hex,
        current_rr: my_ext
            .as_ref()
            .and_then(|e| e.rr)
            .or_else(|| recent_matches.first().map(|m| m.rr_after)),
        peak_tier: my_ext.as_ref().map(|e| e.peak_tier).unwrap_or(0),
        peak_rank_name: my_ext
            .as_ref()
            .map(|e| e.peak_name.clone())
            .unwrap_or_else(|| "Unranked".to_string()),
        games: my_ext.as_ref().and_then(|e| e.games),
        wins: my_ext.as_ref().and_then(|e| e.wins),
        win_rate: my_ext.as_ref().and_then(|e| e.win_rate),
        leaderboard: my_ext.as_ref().and_then(|e| e.leaderboard),
        party_state,
        party_queue_name,
        party_members,
        recent_matches,
        form,
        pings,
        wallet,
        daily_store,
        store_remaining_secs,
        night_market: Vec::new(),
        night_market_remaining_secs: None,
        session,
        top_agents,
        last_dodge,
        dodge_history,
    }
}

pub fn redact_json(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if SENSITIVE_KEYS.contains(&k.as_str()) {
                    out.insert(k.clone(), Value::String("<redacted>".to_string()));
                } else {
                    out.insert(k.clone(), redact_json(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
pub fn demo_match_view(
    assets: &AssetIndex,
    phase_kind: MatchPhaseKind,
    swap_sides: bool,
    extended_enabled: bool,
    loadouts_enabled: bool,
) -> MatchViewModel {
    let sample_skin = |weapon_uuid: &str, weapon_name: &str, skin_name: &str, is_def: bool| {
        let skin_meta = if is_def {
            None
        } else {
            assets
                .weapons
                .skins
                .values()
                .find(|s| s.weapon_uuid == weapon_uuid && s.name.eq_ignore_ascii_case(skin_name))
        };
        let icon_url = if is_def {
            assets
                .weapons
                .weapons
                .get(weapon_uuid)
                .and_then(|w| w.default_icon_url.clone())
                .or_else(|| Some(default_weapon_icon_url(weapon_uuid)))
        } else {
            skin_meta
                .and_then(|s| s.icon_url.clone())
                .or_else(|| {
                    assets
                        .weapons
                        .weapons
                        .get(weapon_uuid)
                        .and_then(|w| w.default_icon_url.clone())
                })
                .or_else(|| Some(default_weapon_icon_url(weapon_uuid)))
        };
        let (rarity_name, rarity_color_hex) = if is_def {
            (None, None)
        } else if let Some(ct) = skin_meta
            .and_then(|s| s.content_tier_uuid.as_deref())
            .and_then(|id| assets.content_tiers.get(id))
        {
            (Some(ct.dev_name.clone()), ct.highlight_color.clone())
        } else if skin_name.contains("Elderflame")
            || skin_name.contains("Protocol")
            || skin_name.contains("Spectrum")
        {
            (Some("Ultra".into()), Some("fad66333".into()))
        } else if skin_name.contains("Kuronami")
            || skin_name.contains("Araxys")
            || skin_name.contains("Prelude")
            || skin_name.contains("Mystbloom")
            || skin_name.contains("Champions")
        {
            (Some("Exclusive".into()), Some("f5955b33".into()))
        } else {
            (Some("Premium".into()), Some("d1548d33".into()))
        };
        EquippedWeapon {
            weapon_uuid: weapon_uuid.to_string(),
            weapon_name: weapon_name.to_string(),
            category: weapon_category(weapon_uuid).to_string(),
            skin_name: skin_name.to_string(),
            short_skin_name: shorten_skin_name(skin_name, weapon_name, is_def),
            icon_url,
            is_default: is_def,
            is_key_inline: is_key_inline_weapon(weapon_uuid),
            rarity_name,
            rarity_color_hex,
        }
    };

    let demo_tier_color = |tier: u32| -> Option<String> {
        assets.tiers.get(&tier).and_then(|t| t.color.clone()).or_else(|| {
            let hex = match tier {
                6..=8 => "a5895d33",
                9..=11 => "bac3c833",
                12..=14 => "ecbb5533",
                15..=17 => "47b1ca33",
                18..=20 => "b489c433",
                _ => "8898ab33",
            };
            Some(hex.to_string())
        })
    };
    let role_icon = |agent_uuid: &str| -> Option<String> {
        assets
            .agents
            .get(agent_uuid)
            .and_then(|a| a.role_icon_url.clone())
    };
    let sample_cards: Vec<(&str, Option<String>)> = assets
        .playercards
        .values()
        .filter_map(|c| c.wide_art.as_ref().map(|u| (u.as_str(), c.small_art.clone())))
        .take(10)
        .collect();
    let pick_card = |idx: usize| -> (Option<String>, Option<String>) {
        sample_cards
            .get(idx)
            .map(|(w, s)| (Some((*w).to_string()), s.clone()))
            .unwrap_or((None, None))
    };

    let build_loadout = |vandal: &str, phantom: &str, op: &str, melee: &str| {
        if !loadouts_enabled {
            return Vec::new();
        }
        let overrides: HashMap<&str, (&str, bool)> = HashMap::from([
            (crate::models::WEAPON_VANDAL, (vandal, vandal.starts_with("Standard"))),
            (crate::models::WEAPON_PHANTOM, (phantom, phantom.starts_with("Standard"))),
            (crate::models::WEAPON_OPERATOR, (op, op.starts_with("Standard"))),
            (crate::models::WEAPON_MELEE, (melee, melee == "Melee")),
            ("e336c6b8-418d-9340-d77f-7a9e4cfe0702", ("Singularity Sheriff", false)),
            ("1baa85b4-4c70-1284-64bb-6481dfc3bb4e", ("Sovereign Ghost", false)),
            ("29a0cfab-485b-f5d5-779a-b59f85e204a8", ("Prime Classic", false)),
            ("462080d1-4035-2937-7c09-27aa2a5c27a7", ("Protocol 781-A Spectre", false)),
            ("ae3de142-4d85-2547-dd26-4e90bed35cf7", ("Araxys Bulldog", false)),
            ("4ade7faa-4cf1-8376-95ef-39884480959b", ("Reaver Guardian", false)),
            ("c4883e50-4494-202c-3ec3-6b8a9284f00b", ("Kuronami Marshal", false)),
        ]);
        let mut list: Vec<EquippedWeapon> = WEAPON_ORDER
            .iter()
            .map(|&wuuid| {
                let wname = assets
                    .weapons
                    .weapons
                    .get(wuuid)
                    .map(|w| w.name.clone())
                    .unwrap_or_else(|| match wuuid {
                        "9c82e19d-4575-0200-1a81-3eacf00cf872" => "Vandal".into(),
                        "ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a" => "Phantom".into(),
                        "a03b24d3-4319-996d-0f8c-94bbfba1dfc7" => "Operator".into(),
                        "2f59173c-4bed-b6c3-2191-dea9b58be9c7" => "Melee".into(),
                        "e336c6b8-418d-9340-d77f-7a9e4cfe0702" => "Sheriff".into(),
                        "1baa85b4-4c70-1284-64bb-6481dfc3bb4e" => "Ghost".into(),
                        "29a0cfab-485b-f5d5-779a-b59f85e204a8" => "Classic".into(),
                        "410b2e0b-4ceb-1321-1727-20858f7f3477" => "Bandit".into(),
                        "44d4e95c-4157-0037-81b2-17841bf2e8e3" => "Frenzy".into(),
                        "42da8ccc-40d5-affc-beec-15aa47b42eda" => "Shorty".into(),
                        "462080d1-4035-2937-7c09-27aa2a5c27a7" => "Spectre".into(),
                        "f7e1b454-4ad4-1063-ec0a-159e56b58941" => "Stinger".into(),
                        "ae3de142-4d85-2547-dd26-4e90bed35cf7" => "Bulldog".into(),
                        "4ade7faa-4cf1-8376-95ef-39884480959b" => "Guardian".into(),
                        "8db0a1bf-4a50-832a-4566-faaaa6d250ca" => "Warden".into(),
                        "5f0aaf7a-4289-3998-d5ff-eb9a5cf7ef5c" => "Outlaw".into(),
                        "c4883e50-4494-202c-3ec3-6b8a9284f00b" => "Marshal".into(),
                        "ec845bf4-4f79-ddda-a3da-0db3774b2794" => "Judge".into(),
                        "910be174-449b-c412-ab22-d0873436b21b" => "Bucky".into(),
                        "55d8a0f4-4274-ca67-fe2c-06ab45efdf58" => "Ares".into(),
                        _ => "Odin".into(),
                    });
                if let Some(&(sname, is_def)) = overrides.get(wuuid) {
                    sample_skin(wuuid, &wname, sname, is_def)
                } else {
                    let sname = format!("Standard {wname}");
                    sample_skin(wuuid, &wname, &sname, true)
                }
            })
            .collect();
        list.sort_by_key(|w| weapon_sort_rank(&w.weapon_uuid));
        list
    };

    let force_lock = phase_kind == MatchPhaseKind::LiveMatch;
    let c0 = pick_card(0);
    let c1 = pick_card(1);
    let c2 = pick_card(2);
    let c3 = pick_card(3);
    let c4 = pick_card(4);
    let mut allies = vec![
        PlayerRowView {
            puuid: "demo-me".into(),
            is_me: true,
            is_captain: true,
            name: Some("Outcast".into()),
            tag: Some("IND".into()),
            name_hidden: false,
            level: Some(184),
            agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()),
            agent_name: Some("Jett".into()),
            agent_role: Some("Duelist".into()),
            agent_role_icon_url: role_icon("add6443a-41bd-e414-f6ad-e58d267f4e95"),
            card_wide_url: c0.0,
            card_small_url: c0.1,
            player_title: Some("Vanguard".into()),
            lock_state: LockState::Locked,
            rank: RankView { tier: 14, name: "Gold 3".into(), division: "Gold".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(14) },
            party: Some("A".into()),
            extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(14), rr: Some(68), peak_tier: 17, peak_name: "Platinum 3".into(), games: Some(34), wins: Some(19), win_rate: Some(56), leaderboard: None, win_streak: Some(2) }),
            loadout: build_loadout("Kuronami Vandal", "Recon Phantom", "Reaver Operator", "Kuronami no Yaiba"),
            ..Default::default()
        },
        PlayerRowView {
            puuid: "demo-p2".into(),
            is_me: false,
            is_captain: false,
            name: Some("in3Exo".into()),
            tag: Some("vexxx".into()),
            name_hidden: false,
            level: Some(142),
            agent_id: Some("efba5359-4016-a1e5-7626-b1ae76895940".into()),
            agent_name: Some("Vyse".into()),
            agent_role: Some("Sentinel".into()),
            agent_role_icon_url: role_icon("efba5359-4016-a1e5-7626-b1ae76895940"),
            card_wide_url: c1.0,
            card_small_url: c1.1,
            player_title: Some("Silent Sentinel".into()),
            lock_state: if force_lock { LockState::Locked } else { LockState::Selecting },
            rank: RankView { tier: 13, name: "Gold 2".into(), division: "Gold".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(13) },
            party: Some("A".into()),
            extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(13), rr: Some(42), peak_tier: 15, peak_name: "Platinum 1".into(), games: Some(51), wins: Some(27), win_rate: Some(53), leaderboard: None, win_streak: None }),
            encounter: Some(crate::models::EncounterSummary {
                times_with: 4,
                wins_with: 3,
                times_against: 1,
                wins_against: 1,
                last_seen_unix: 1796800000,
                last_agent: Some("Vyse".into()),
            }),
            loadout: build_loadout("Elderflame Vandal", "Araxys Phantom", "Celestia Operator", "Hieroscape Blades"),
            ..Default::default()
        },
        PlayerRowView {
            puuid: "demo-p3".into(),
            is_me: false,
            is_captain: false,
            name: None,
            tag: None,
            name_hidden: true,
            level: None,
            agent_id: Some("8e253930-4c05-31dd-1b6c-968525494517".into()),
            agent_name: Some("Omen".into()),
            agent_role: Some("Controller".into()),
            agent_role_icon_url: role_icon("8e253930-4c05-31dd-1b6c-968525494517"),
            card_wide_url: c2.0,
            card_small_url: c2.1,
            player_title: Some("Shadow Walker".into()),
            lock_state: LockState::Locked,
            rank: RankView { tier: 15, name: "Platinum 1".into(), division: "Platinum".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(15) },
            party: None,
            extended: None,
            loadout: build_loadout("Gaia's Vengeance Vandal", "Mystbloom Phantom", "Araxys Operator", "XERØFANG Knife"),
            ..Default::default()
        },
        PlayerRowView {
            puuid: "demo-p4".into(),
            is_me: false,
            is_captain: false,
            name: Some("Kestrel".into()),
            tag: Some("8181".into()),
            name_hidden: false,
            level: Some(96),
            agent_id: Some("320b2a48-4d9b-a075-30f1-1f93a9b638fa".into()),
            agent_name: Some("Sova".into()),
            agent_role: Some("Initiator".into()),
            agent_role_icon_url: role_icon("320b2a48-4d9b-a075-30f1-1f93a9b638fa"),
            card_wide_url: c3.0,
            card_small_url: c3.1,
            player_title: Some("Hunter".into()),
            lock_state: LockState::Locked,
            rank: RankView { tier: 10, name: "Silver 2".into(), division: "Silver".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(10) },
            party: None,
            extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(10), rr: Some(19), peak_tier: 12, peak_name: "Gold 1".into(), games: Some(18), wins: Some(9), win_rate: Some(50), leaderboard: None, win_streak: None }),
            loadout: build_loadout("Prime Vandal", "Standard Phantom", "Standard Operator", "Melee"),
            ..Default::default()
        },
        PlayerRowView {
            puuid: "demo-p5".into(),
            is_me: false,
            is_captain: false,
            name: Some("Strafe".into()),
            tag: Some("APAC".into()),
            name_hidden: false,
            level: Some(34),
            agent_id: if force_lock { Some("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc".into()) } else { None },
            agent_name: force_lock.then(|| "Reyna".into()),
            agent_role: force_lock.then(|| "Duelist".into()),
            agent_role_icon_url: if force_lock { role_icon("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc") } else { None },
            card_wide_url: c4.0,
            card_small_url: c4.1,
            player_title: None,
            lock_state: if force_lock { LockState::Locked } else { LockState::None },
            rank: RankView { tier: 12, name: "Gold 1".into(), division: "Gold".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(12) },
            party: None,
            extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(12), rr: Some(81), peak_tier: 14, peak_name: "Gold 3".into(), games: Some(22), wins: Some(15), win_rate: Some(68), leaderboard: None, win_streak: Some(3) }),
            win_streak: Some(3),
            loadout: build_loadout("Reaver Vandal", "Protocol 781-A Phantom", "Elderflame Operator", "Champions 2024 Blade"),
            ..Default::default()
        },
    ];

    let e0 = pick_card(5);
    let e1 = pick_card(6);
    let e2 = pick_card(7);
    let e3 = pick_card(8);
    let e4 = pick_card(9);
    let mut enemies = if phase_kind == MatchPhaseKind::LiveMatch {
        vec![
            PlayerRowView {
                puuid: "demo-e1".into(),
                is_me: false,
                is_captain: true,
                name: Some("Vortex".into()),
                tag: Some("SG1".into()),
                name_hidden: false,
                level: Some(211),
                agent_id: Some("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc".into()),
                agent_name: Some("Reyna".into()),
                agent_role: Some("Duelist".into()),
                agent_role_icon_url: role_icon("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc"),
                card_wide_url: e0.0,
                card_small_url: e0.1,
                player_title: Some("Clutch King".into()),
                lock_state: LockState::Locked,
                rank: RankView { tier: 15, name: "Platinum 1".into(), division: "Platinum".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(15) },
                party: Some("B".into()),
                extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(15), rr: Some(74), peak_tier: 19, peak_name: "Diamond 2".into(), games: Some(40), wins: Some(24), win_rate: Some(60), leaderboard: None, win_streak: Some(4) }),
                win_streak: Some(4),
                encounter: Some(crate::models::EncounterSummary {
                    times_with: 0,
                    wins_with: 0,
                    times_against: 2,
                    wins_against: 1,
                    last_seen_unix: 1796780000,
                    last_agent: Some("Reyna".into()),
                }),
                loadout: build_loadout("Prelude to Chaos Vandal", "Oni Phantom", "Ion Operator", "RGX 11z Pro Firefly"),
                ..Default::default()
            },
            PlayerRowView {
                puuid: "demo-e2".into(),
                is_me: false,
                is_captain: false,
                name: Some("Nyx".into()),
                tag: Some("404".into()),
                name_hidden: false,
                level: Some(135),
                agent_id: Some("1dbf2edd-4729-0984-3115-daa5eed44993".into()),
                agent_name: Some("Clove".into()),
                agent_role: Some("Controller".into()),
                agent_role_icon_url: role_icon("1dbf2edd-4729-0984-3115-daa5eed44993"),
                card_wide_url: e1.0,
                card_small_url: e1.1,
                player_title: None,
                lock_state: LockState::Locked,
                rank: RankView { tier: 14, name: "Gold 3".into(), division: "Gold".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(14) },
                party: Some("B".into()),
                extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(14), rr: Some(33), peak_tier: 15, peak_name: "Platinum 1".into(), games: Some(28), wins: Some(14), win_rate: Some(50), leaderboard: None, win_streak: None }),
                loadout: build_loadout("Araxys Vandal", "Mystbloom Phantom", "Standard Operator", "Biomancer Blade"),
                ..Default::default()
            },
            PlayerRowView {
                puuid: "demo-e3".into(),
                is_me: false,
                is_captain: false,
                name: Some("CipherX".into()),
                tag: Some("MUM".into()),
                name_hidden: false,
                level: Some(88),
                agent_id: Some("117ed9e3-49f3-6512-3ccf-0cada7e3823b".into()),
                agent_name: Some("Cypher".into()),
                agent_role: Some("Sentinel".into()),
                agent_role_icon_url: role_icon("117ed9e3-49f3-6512-3ccf-0cada7e3823b"),
                card_wide_url: e2.0,
                card_small_url: e2.1,
                player_title: Some("Information Broker".into()),
                lock_state: LockState::Locked,
                rank: RankView { tier: 12, name: "Gold 1".into(), division: "Gold".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(12) },
                party: None,
                extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(12), rr: Some(55), peak_tier: 14, peak_name: "Gold 3".into(), games: Some(31), wins: Some(15), win_rate: Some(48), leaderboard: None, win_streak: None }),
                loadout: build_loadout("Standard Vandal", "Spectrum Phantom", "Standard Operator", "Melee"),
                ..Default::default()
            },
            PlayerRowView {
                puuid: "demo-e4".into(),
                is_me: false,
                is_captain: false,
                name: None,
                tag: None,
                name_hidden: true,
                level: None,
                agent_id: Some("6f2a04ca-43e0-be17-7f36-b3908627744d".into()),
                agent_name: Some("Skye".into()),
                agent_role: Some("Initiator".into()),
                agent_role_icon_url: role_icon("6f2a04ca-43e0-be17-7f36-b3908627744d"),
                card_wide_url: e3.0,
                card_small_url: e3.1,
                player_title: None,
                lock_state: LockState::Locked,
                rank: RankView { tier: 13, name: "Gold 2".into(), division: "Gold".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(13) },
                party: None,
                extended: None,
                loadout: build_loadout("Forsaken Vandal", "Ruination Phantom", "Forsaken Operator", "Onimaru Kunitsuna"),
                ..Default::default()
            },
            PlayerRowView {
                puuid: "demo-e5".into(),
                is_me: false,
                is_captain: false,
                name: Some("Blitz".into()),
                tag: Some("999".into()),
                name_hidden: false,
                level: Some(71),
                agent_id: Some("bb2a4828-46eb-8cd1-e765-15848195d751".into()),
                agent_name: Some("Neon".into()),
                agent_role: Some("Duelist".into()),
                agent_role_icon_url: role_icon("bb2a4828-46eb-8cd1-e765-15848195d751"),
                card_wide_url: e4.0,
                card_small_url: e4.1,
                player_title: Some("High Voltage".into()),
                lock_state: LockState::Locked,
                rank: RankView { tier: 11, name: "Silver 3".into(), division: "Silver".into(), ranked: true, leaderboard: None, color_hex: demo_tier_color(11) },
                party: None,
                extended: extended_enabled.then(|| ExtendedStats { current_tier: Some(11), rr: Some(90), peak_tier: 13, peak_name: "Gold 2".into(), games: Some(15), wins: Some(9), win_rate: Some(60), leaderboard: None, win_streak: None }),
                loadout: build_loadout("Champions 2023 Vandal", "Nocturnum Phantom", "Standard Operator", "VCT LOCK//IN Misericórdia"),
                ..Default::default()
            },
        ]
    } else {
        Vec::new()
    };

    for row in allies.iter_mut().chain(enemies.iter_mut()) {
        row.threats = compute_threat_badges(row);
    }

    let ally_comp = compute_team_comp(&allies);
    let enemy_comp = compute_team_comp(&enemies);
    let comp_suggestions = crate::meta::compute_smart_comp_suggestions(
        "/Game/Maps/Juliett/Juliett",
        &allies,
        Some(13.0),
        None,
    );
    let live_score = if force_lock {
        Some(compute_live_score_info("competitive", 7, 6))
    } else {
        None
    };
    let swapped_half = live_score.as_ref().is_some_and(|l| l.halftime_swapped);
    let (ally_side, enemy_side) =
        side_labels_for_match("competitive", Some("Red"), swap_sides, swapped_half);
    let map_splash_url = assets
        .maps
        .get("/Game/Maps/Juliett/Juliett")
        .and_then(|m| m.splash_url.clone());

    MatchViewModel {
        phase_kind,
        mode_kind: GameModeKind::TacticalBomb,
        match_id: if force_lock {
            "demo-live-5v5".into()
        } else {
            "demo-pregame-match".into()
        },
        map_id: "/Game/Maps/Juliett/Juliett".into(),
        map_name: "Sunset".into(),
        map_splash_url,
        queue_id: "competitive".into(),
        queue_name: "Competitive".into(),
        is_ranked: true,
        ally_team_id: Some("Red".into()),
        enemy_team_id: Some("Blue".into()),
        ally_side_label: ally_side,
        enemy_side_label: enemy_side,
        phase_state: if force_lock {
            "IN_PROGRESS".into()
        } else {
            "character_select_active".into()
        },
        seconds_left: (!force_lock).then_some(37.0),
        captured_at: Instant::now(),
        server_pod_id: Some("aresriot.aws-rclusterprod-mum1-1.ap-gp-mumbai-1".into()),
        server_city: Some("mumbai".into()),
        live_score,
        allies,
        enemies,
        ally_summary: TeamSummary {
            locked: if force_lock { 5 } else { 3 },
            total: 5,
            ranked_count: 5,
            avg_tier: Some(11.6),
            avg_rank: Some("Silver 3".into()),
            stacks: vec![PartyStack {
                letter: "A".into(),
                members: vec!["demo-me".into(), "demo-p2".into()],
            }],
            comp: ally_comp,
        },
        enemy_summary: if force_lock {
            TeamSummary {
                locked: 5,
                total: 5,
                ranked_count: 5,
                avg_tier: Some(13.0),
                avg_rank: Some("Gold 2".into()),
                stacks: vec![PartyStack {
                    letter: "B".into(),
                    members: vec!["demo-e1".into(), "demo-e2".into()],
                }],
                comp: enemy_comp,
            }
        } else {
            TeamSummary::default()
        },
        comp_suggestions,
        is_demo: true,
    }
}

#[cfg(test)]
pub fn demo_career_view(assets: &AssetIndex) -> CareerHubView {
    let dodge = DodgeEvent {
        match_id: "demo-dodged-1".into(),
        map_id: "/Game/Maps/Pitt/Pitt".into(),
        map_name: "Pearl".into(),
        queue_name: "Competitive".into(),
        side_label: "ATTACK".into(),
        locked_count: 4,
        total_count: 5,
        seconds_remaining: Some(12),
        detected_at_unix: 0,
    };

    let sample_offer = |weapon_uuid: &str, weapon: &str, skin_name: &str, cost: u32, fallback_hex: &str, fallback_rar: &str| {
        let skin = assets
            .weapons
            .skins
            .values()
            .find(|s| s.weapon_uuid == weapon_uuid && s.name.eq_ignore_ascii_case(skin_name));
        let (rarity_name, rarity_color_hex) = skin
            .and_then(|s| s.content_tier_uuid.as_deref())
            .and_then(|id| assets.content_tiers.get(id))
            .map(|ct| (Some(ct.dev_name.clone()), ct.highlight_color.clone()))
            .unwrap_or_else(|| (Some(fallback_rar.into()), Some(fallback_hex.into())));
        DailyOfferView {
            offer_id: skin_name.to_ascii_lowercase(),
            weapon_name: weapon.into(),
            skin_name: skin_name.into(),
            skin_uuid: skin.map(|s| s.uuid.clone()),
            icon_url: skin.and_then(|s| s.icon_url.clone()),
            vp_cost: cost,
            rarity_name,
            rarity_color_hex,
        }
    };

    let vandal_icon = assets.weapons.weapons.get(crate::models::WEAPON_VANDAL).and_then(|w| w.default_icon_url.clone());
    let demo_rounds = (1..=12u32)
        .map(|r| RoundDetailView {
            round_num: r,
            ally_won: !matches!(r, 2 | 4 | 7 | 10),
            result_code: if r % 4 == 0 { "DEFUSED" } else if r % 3 == 0 { "DETONATED" } else { "ELIM" }.into(),
            plant_site: (r % 3 == 0).then(|| if r % 2 == 0 { "B" } else { "A" }.into()),
            ally_buy_tier: if r == 1 { "ECO" } else if r % 5 == 0 { "HALF" } else { "FULL" }.into(),
            enemy_buy_tier: if r == 2 { "FULL" } else if r % 4 == 0 { "ECO" } else { "FULL" }.into(),
            ally_loadout_val: if r == 1 { 4200 } else { 22400 },
            enemy_loadout_val: if r % 4 == 0 { 6500 } else { 21800 },
            my_kills: if r % 3 == 1 { 2 } else { 1 },
            my_died: matches!(r, 2 | 7 | 10),
            my_weapon_name: Some("Vandal".into()),
            my_weapon_icon_url: vandal_icon.clone(),
        })
        .collect();
    let demo_kill_pins = vec![
        KillPinView { round_num: 1, killer_puuid: "demo-me".into(), killer_name: "Outcast".into(), killer_is_ally: true, killer_is_me: true, killer_agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()), victim_puuid: "demo-e1".into(), victim_name: "Vortex".into(), victim_is_ally: false, victim_is_me: false, killer_uv: Some([0.672, 0.547]), victim_uv: [0.750, 0.438], weapon_name: "Ghost".into(), is_first_blood: true, ..Default::default() },
        KillPinView { round_num: 3, killer_puuid: "demo-me".into(), killer_name: "Outcast".into(), killer_is_ally: true, killer_is_me: true, killer_agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()), victim_puuid: "demo-e2".into(), victim_name: "Nyx".into(), victim_is_ally: false, victim_is_me: false, killer_uv: Some([0.059, 0.672]), victim_uv: [0.235, 0.531], weapon_name: "Vandal".into(), is_first_blood: false, ..Default::default() },
        KillPinView { round_num: 5, killer_puuid: "demo-e1".into(), killer_name: "Vortex".into(), killer_is_ally: false, killer_is_me: false, killer_agent_id: Some("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc".into()), victim_puuid: "demo-me".into(), victim_name: "Outcast".into(), victim_is_ally: true, victim_is_me: true, killer_uv: Some([0.344, 0.360]), victim_uv: [0.406, 0.562], weapon_name: "Vandal".into(), is_first_blood: true, ..Default::default() },
        KillPinView { round_num: 8, killer_puuid: "demo-me".into(), killer_name: "Outcast".into(), killer_is_ally: true, killer_is_me: true, killer_agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()), victim_puuid: "demo-e3".into(), victim_name: "CipherX".into(), victim_is_ally: false, victim_is_me: false, killer_uv: Some([0.044, 0.562]), victim_uv: [0.126, 0.344], weapon_name: "Operator".into(), is_first_blood: false, ..Default::default() },
    ];

    let demo_scoreboard = PostMatchScoreboard {
        ally_rounds: 13,
        enemy_rounds: 8,
        allies: vec![
            PostMatchPlayerStat { puuid: "demo-me".into(), is_me: true, name: "Outcast".into(), tag: "IND".into(), team_id: "Red".into(), agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()), agent_name: Some("Jett".into()), rank_tier: 14, rank_name: "Gold 3".into(), rank_color_hex: Some("ecbb55ff".into()), acs: 284, kills: 22, deaths: 14, assists: 5, hs_pct: 29, first_bloods: 5, adr: 178, kast_pct: 81, multikills: 2, best_multikill: 4, clutches: 1 },
            PostMatchPlayerStat { puuid: "demo-p2".into(), is_me: false, name: "in3Exo".into(), tag: "vexxx".into(), team_id: "Red".into(), agent_id: Some("efba5359-4016-a1e5-7626-b1ae76895940".into()), agent_name: Some("Vyse".into()), rank_tier: 13, rank_name: "Gold 2".into(), rank_color_hex: Some("ecbb55ff".into()), acs: 231, kills: 17, deaths: 12, assists: 7, hs_pct: 24, first_bloods: 2, adr: 149, kast_pct: 76, multikills: 1, best_multikill: 3, clutches: 1 },
            PostMatchPlayerStat { puuid: "demo-p3".into(), is_me: false, name: "PhantomX".into(), tag: "01".into(), team_id: "Red".into(), agent_id: Some("8e253930-4c05-31dd-1b6c-968525494517".into()), agent_name: Some("Omen".into()), rank_tier: 15, rank_name: "Platinum 1".into(), rank_color_hex: Some("47b1caff".into()), acs: 196, kills: 15, deaths: 13, assists: 9, hs_pct: 21, first_bloods: 1, adr: 128, kast_pct: 71, multikills: 0, best_multikill: 2, clutches: 0 },
            PostMatchPlayerStat { puuid: "demo-p4".into(), is_me: false, name: "Kestrel".into(), tag: "8181".into(), team_id: "Red".into(), agent_id: Some("320b2a48-4d9b-a075-30f1-1f93a9b638fa".into()), agent_name: Some("Sova".into()), rank_tier: 12, rank_name: "Gold 1".into(), rank_color_hex: Some("ecbb55ff".into()), acs: 174, kills: 13, deaths: 14, assists: 8, hs_pct: 18, first_bloods: 2, adr: 118, kast_pct: 67, multikills: 0, best_multikill: 2, clutches: 0 },
            PostMatchPlayerStat { puuid: "demo-p5".into(), is_me: false, name: "Strafe".into(), tag: "APAC".into(), team_id: "Red".into(), agent_id: Some("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc".into()), agent_name: Some("Reyna".into()), rank_tier: 11, rank_name: "Silver 3".into(), rank_color_hex: Some("bac3c8ff".into()), acs: 162, kills: 12, deaths: 16, assists: 4, hs_pct: 22, first_bloods: 1, adr: 109, kast_pct: 57, multikills: 0, best_multikill: 2, clutches: 0 },
        ],
        enemies: vec![
            PostMatchPlayerStat { puuid: "demo-e1".into(), is_me: false, name: "Vortex".into(), tag: "SG1".into(), team_id: "Blue".into(), agent_id: Some("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc".into()), agent_name: Some("Reyna".into()), rank_tier: 15, rank_name: "Platinum 1".into(), rank_color_hex: Some("47b1caff".into()), acs: 266, kills: 20, deaths: 16, assists: 4, hs_pct: 27, first_bloods: 4, adr: 169, kast_pct: 71, multikills: 2, best_multikill: 3, clutches: 1 },
            PostMatchPlayerStat { puuid: "demo-e2".into(), is_me: false, name: "Nyx".into(), tag: "404".into(), team_id: "Blue".into(), agent_id: Some("1dbf2edd-4729-0984-3115-daa5eed44993".into()), agent_name: Some("Clove".into()), rank_tier: 14, rank_name: "Gold 3".into(), rank_color_hex: Some("ecbb55ff".into()), acs: 212, kills: 15, deaths: 16, assists: 8, hs_pct: 20, first_bloods: 3, adr: 141, kast_pct: 67, multikills: 1, best_multikill: 3, clutches: 0 },
            PostMatchPlayerStat { puuid: "demo-e3".into(), is_me: false, name: "CipherX".into(), tag: "MUM".into(), team_id: "Blue".into(), agent_id: Some("117ed9e3-49f3-6512-3ccf-0cada7e3823b".into()), agent_name: Some("Cypher".into()), rank_tier: 13, rank_name: "Gold 2".into(), rank_color_hex: Some("ecbb55ff".into()), acs: 185, kills: 14, deaths: 15, assists: 5, hs_pct: 19, first_bloods: 1, adr: 121, kast_pct: 62, multikills: 0, best_multikill: 2, clutches: 0 },
            PostMatchPlayerStat { puuid: "demo-e4".into(), is_me: false, name: "SkyeMain".into(), tag: "IND".into(), team_id: "Blue".into(), agent_id: Some("6f2a04ca-43e0-be17-7f36-b3908627744d".into()), agent_name: Some("Skye".into()), rank_tier: 12, rank_name: "Gold 1".into(), rank_color_hex: Some("ecbb55ff".into()), acs: 160, kills: 11, deaths: 16, assists: 9, hs_pct: 16, first_bloods: 1, adr: 108, kast_pct: 62, multikills: 0, best_multikill: 2, clutches: 0 },
            PostMatchPlayerStat { puuid: "demo-e5".into(), is_me: false, name: "Blitz".into(), tag: "999".into(), team_id: "Blue".into(), agent_id: Some("bb2a4828-46eb-8cd1-e765-15848195d751".into()), agent_name: Some("Neon".into()), rank_tier: 11, rank_name: "Silver 3".into(), rank_color_hex: Some("bac3c8ff".into()), acs: 141, kills: 9, deaths: 16, assists: 3, hs_pct: 15, first_bloods: 1, adr: 95, kast_pct: 52, multikills: 0, best_multikill: 2, clutches: 0 },
        ],
        rounds: demo_rounds,
        kill_pins: demo_kill_pins,
    };

    let recent_matches = vec![
        RecentMatchView {
            match_id: "rm-1".into(),
            map_id: "/Game/Maps/Juliett/Juliett".into(),
            map_name: "Sunset".into(),
            queue_name: "Competitive".into(),
            agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()),
            agent_name: Some("Jett".into()),
            tier_after: 14,
            rank_after: "Gold 3".into(),
            rr_after: 68,
            rr_delta: 23,
            perf_bonus: 4,
            movement: "INCREASED".into(),
            score_text: Some("13 - 8".into()),
            kda_text: Some("22 / 14 / 5".into()),
            kills: Some(22),
            deaths: Some(14),
            assists: Some(5),
            acs: Some(284),
            hs_pct: Some(29),
            won: Some(true),
            start_time_ms: 0,
            scoreboard: Some(demo_scoreboard.clone()),
        },
        RecentMatchView {
            match_id: "rm-2".into(),
            map_id: "/Game/Maps/Ascent/Ascent".into(),
            map_name: "Ascent".into(),
            queue_name: "Competitive".into(),
            agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()),
            agent_name: Some("Jett".into()),
            tier_after: 14,
            rank_after: "Gold 3".into(),
            rr_after: 45,
            rr_delta: -15,
            perf_bonus: 0,
            movement: "DECREASED".into(),
            score_text: Some("10 - 13".into()),
            kda_text: Some("18 / 17 / 3".into()),
            kills: Some(18),
            deaths: Some(17),
            assists: Some(3),
            acs: Some(238),
            hs_pct: Some(24),
            won: Some(false),
            start_time_ms: 0,
            scoreboard: Some(demo_scoreboard.clone()),
        },
        RecentMatchView {
            match_id: "rm-3".into(),
            map_id: "/Game/Maps/Triad/Triad".into(),
            map_name: "Haven".into(),
            queue_name: "Competitive".into(),
            agent_id: Some("8e253930-4c05-31dd-1b6c-968525494517".into()),
            agent_name: Some("Omen".into()),
            tier_after: 14,
            rank_after: "Gold 3".into(),
            rr_after: 60,
            rr_delta: 19,
            perf_bonus: 2,
            movement: "INCREASED".into(),
            score_text: Some("13 - 11".into()),
            kda_text: Some("16 / 15 / 11".into()),
            kills: Some(16),
            deaths: Some(15),
            assists: Some(11),
            acs: Some(215),
            hs_pct: Some(22),
            won: Some(true),
            start_time_ms: 0,
            scoreboard: Some(demo_scoreboard),
        },
    ];
    let form = compute_career_form(&recent_matches);
    let (session, top_agents) = compute_session_and_mastery(&recent_matches);
    let nm_sample = |weapon_uuid: &str, weapon: &str, skin_name: &str, base_vp: u32, disc_pct: u32| {
        let base = sample_offer(weapon_uuid, weapon, skin_name, base_vp, "d1548d33", "Premium");
        NightMarketOfferView {
            offer_id: base.offer_id,
            weapon_name: base.weapon_name,
            skin_name: base.skin_name,
            skin_uuid: base.skin_uuid,
            icon_url: base.icon_url,
            base_vp,
            discount_pct: disc_pct,
            discount_vp: (base_vp * (100 - disc_pct)) / 100,
            rarity_name: base.rarity_name,
            rarity_color_hex: base.rarity_color_hex,
        }
    };

    CareerHubView {
        my_puuid: "demo-me".into(),
        my_name: Some("Outcast".into()),
        my_tag: Some("IND".into()),
        my_level: Some(184),
        my_card_wide_url: assets
            .playercards
            .values()
            .find_map(|c| c.wide_art.clone()),
        my_title: Some("Vanguard".into()),
        current_tier: 14,
        current_rank_name: "Gold 3".into(),
        current_rank_color_hex: assets.tiers.get(&14).and_then(|t| t.color.clone()),
        current_rr: Some(68),
        peak_tier: 17,
        peak_rank_name: "Platinum 3".into(),
        games: Some(34),
        wins: Some(19),
        win_rate: Some(56),
        leaderboard: None,
        party_state: "MATCHMAKING".into(),
        party_queue_name: "Competitive".into(),
        party_members: vec![
            PartyMemberView {
                puuid: "demo-me".into(),
                name: Some("Outcast".into()),
                tag: Some("IND".into()),
                level: Some(184),
                rank_tier: 14,
                rank_name: "Gold 3".into(),
                is_ready: true,
                is_owner: true,
                is_me: true,
            },
            PartyMemberView {
                puuid: "demo-p2".into(),
                name: Some("in3Exo".into()),
                tag: Some("vexxx".into()),
                level: Some(142),
                rank_tier: 13,
                rank_name: "Gold 2".into(),
                is_ready: true,
                is_owner: false,
                is_me: false,
            },
        ],
        recent_matches,
        form,
        pings: vec![
            ServerPingView { pod_id: "mum1".into(), city: "mumbai".into(), ping_ms: 19 },
            ServerPingView { pod_id: "sgp1".into(), city: "singapore".into(), ping_ms: 58 },
            ServerPingView { pod_id: "hkg1".into(), city: "hongkong".into(), ping_ms: 94 },
        ],
        wallet: Some(WalletBalanceView {
            vp: 1450,
            vp_icon_url: assets.currencies.get(CURRENCY_VP).and_then(|c| c.icon_url.clone()),
            radianite: 120,
            rp_icon_url: assets.currencies.get(CURRENCY_RADIANITE).and_then(|c| c.icon_url.clone()),
            kingdom_credits: 8200,
            kc_icon_url: assets.currencies.get(CURRENCY_KINGDOM_CREDITS).and_then(|c| c.icon_url.clone()),
        }),
        daily_store: vec![
            sample_offer(crate::models::WEAPON_VANDAL, "Vandal", "Kuronami Vandal", 2375, "f5955b33", "Exclusive"),
            sample_offer(crate::models::WEAPON_PHANTOM, "Phantom", "Recon Phantom", 1775, "d1548d33", "Premium"),
            sample_offer("e336c6b8-418d-9340-d77f-7a9e4cfe0702", "Sheriff", "Singularity Sheriff", 2175, "f5955b33", "Exclusive"),
            sample_offer(crate::models::WEAPON_OPERATOR, "Operator", "Elderflame Operator", 2475, "fad66333", "Ultra"),
        ],
        store_remaining_secs: Some(14 * 3600 + 22 * 60),
        night_market: vec![
            nm_sample(crate::models::WEAPON_VANDAL, "Vandal", "Reaver Vandal", 1775, 42),
            nm_sample(crate::models::WEAPON_PHANTOM, "Phantom", "Ion Phantom", 1775, 31),
            nm_sample("1baa85b4-4c70-1284-64bb-6481dfc3bb4e", "Ghost", "Sovereign Ghost", 1775, 24),
            nm_sample(crate::models::WEAPON_MELEE, "Melee", "Xenohunter Knife", 3550, 38),
        ],
        night_market_remaining_secs: Some(5 * 86400 + 6 * 3600),
        session,
        top_agents,
        last_dodge: Some(dodge.clone()),
        dodge_history: vec![dodge],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{SkinMeta, WeaponAssetIndex, WeaponMeta};
    use serde_json::json;

    #[test]
    fn test_ranks_versions_nameservice_and_core_loadouts() {
        assert_eq!(rank_name(3), "Iron 1");
        assert_eq!(rank_name(26), "Immortal 3");
        assert_eq!(rank_name(27), "Radiant");
        assert_eq!(rank_name(14), "Gold 3");
        assert_eq!(
            normalize_client_version("release-09.08-12-2849102"),
            "release-09.08-shipping-12-2849102"
        );
        assert_eq!(
            parse_account_xp_level(&json!({"Progress": {"Level": 184, "XP": 1200}})),
            Some(184)
        );
        assert_eq!(parse_account_xp_level(&json!({"Progress": {"Level": 0}})), None);

        let ns = parse_name_service(&json!([
            {"Subject": "p1", "GameName": "Outcast", "TagLine": "IND"},
            {"Subject": "p2", "GameName": "", "TagLine": ""}
        ]));
        assert_eq!(ns.get("p1"), Some(&("Outcast".into(), "IND".into())));
        assert!(!ns.contains_key("p2"));

        let mut assets = AssetIndex::default();
        let vandal = crate::models::WEAPON_VANDAL.to_string();
        assets.weapons = WeaponAssetIndex {
            weapons: HashMap::from([(
                vandal.clone(),
                WeaponMeta {
                    uuid: vandal.clone(),
                    name: "Vandal".into(),
                    default_skin_uuid: "def-vandal".into(),
                    default_icon_url: Some("def.png".into()),
                    shop_cost: Some(2900),
                },
            )]),
            skins: HashMap::from([(
                "kuronami".into(),
                SkinMeta {
                    uuid: "kuronami".into(),
                    name: "Kuronami Vandal".into(),
                    weapon_uuid: vandal.clone(),
                    icon_url: Some("kuronami.png".into()),
                    is_default: false,
                    content_tier_uuid: None,
                },
            )]),
            chroma_to_skin: HashMap::new(),
            level_to_skin: HashMap::new(),
        };

        let core_loadouts = json!({
            "Loadouts": [{
                "CharacterID": "add6443a-41bd-e414-f6ad-e58d267f4e95",
                "Loadout": {
                    "Subject": "enemy-1",
                    "Items": {
                        "9c82e19d-4575-0200-1a81-3eacf00cf872": {
                            "ID": "9c82e19d-4575-0200-1a81-3eacf00cf872",
                            "Sockets": {
                                "bcef87d6-209b-46c6-8b19-fbe40bd95abc": {"Item": {"ID": "kuronami"}}
                            }
                        }
                    }
                }
            }]
        });
        let allowed = HashSet::from(["enemy-1".into()]);
        let parsed = parse_loadouts(&core_loadouts, &allowed, &assets);
        assert_eq!(parsed["enemy-1"][0].skin_name, "Kuronami Vandal");
    }

    #[test]
    fn test_mmr_fallback_to_latest_and_core_game_rank_level_fill() {
        let mmr = json!({
            "IsActRankBadgeHidden": false,
            "LatestCompetitiveUpdate": {
                "SeasonID": "season-latest",
                "TierAfterUpdate": 15,
                "RankedRatingAfterUpdate": 77
            },
            "QueueSkills": {
                "competitive": {
                    "SeasonalInfoBySeasonID": {
                        "season-latest": {
                            "CompetitiveTier": 15,
                            "RankedRating": 77,
                            "NumberOfGames": 12,
                            "NumberOfWins": 7
                        }
                    }
                }
            }
        });
        let ext = summarize_mmr(&mmr, Some("missing-season"), Some("season-latest")).unwrap();
        assert_eq!(ext.current_tier, Some(15));
        assert_eq!(ext.rr, Some(77));
        assert_eq!(ext.peak_tier, 15);
        assert_eq!(ext.win_rate, Some(58));

        let core_match = json!({
            "MatchID": "m1",
            "MapID": "/Game/Maps/Juliett/Juliett",
            "ModeID": "/Game/GameModes/Bomb/BombGameMode.BombGameMode_C",
            "GamePodID": "aresriot.aws-rclusterprod-mum1-1.ap-gp-mumbai-1",
            "Players": [
                {"Subject": "me", "TeamID": "Red", "CharacterID": "add6443a-41bd-e414-f6ad-e58d267f4e95", "CompetitiveTier": 0, "PlayerIdentity": {"AccountLevel": 0, "Incognito": false, "HideAccountLevel": false}, "SeasonalBadgeInfo": {}},
                {"Subject": "e1", "TeamID": "Blue", "CharacterID": "ded3520f-4264-bfed-162d-b080e2abccf9", "CompetitiveTier": 0, "PlayerIdentity": {"AccountLevel": 0, "Incognito": true, "HideAccountLevel": true}, "SeasonalBadgeInfo": {}},
                {"Subject": "e2", "TeamID": "Blue", "CharacterID": "", "CompetitiveTier": 0, "PlayerIdentity": {"AccountLevel": 0, "Incognito": false, "HideAccountLevel": false}, "SeasonalBadgeInfo": {}}
            ]
        });
        let presences = PresenceBundle {
            levels: HashMap::from([("e2".into(), 111)]),
            tiers: HashMap::from([("e2".into(), 16)]),
            ..Default::default()
        };
        let extra = ExtraPlayerSources {
            presences: Some(&presences),
            my_account_xp_level: Some(184),
            henrik_levels: None,
            ..Default::default()
        };
        let vm = build_core_game_view_model(
            &core_match,
            "me",
            Some(("competitive", "Competitive", true)),
            &HashMap::from([("e1".into(), ("HiddenName".into(), "000".into()))]),
            &HashMap::new(),
            &HashMap::from([("me".into(), ext)]),
            &HashMap::new(),
            &AssetIndex::default(),
            &extra,
            false,
        );
        assert_eq!(vm.phase_kind, MatchPhaseKind::LiveMatch);
        // me gets level from account_xp and tier 15 from MMR fallback!
        assert_eq!(vm.allies[0].level, Some(184));
        assert_eq!(vm.allies[0].rank.tier, 15);
        assert_eq!(vm.allies[0].rank.name, "Platinum 1");
        // e1 has HideAccountLevel: true -> None even if fallback exists!
        assert!(vm.enemies[0].name_hidden && vm.enemies[0].name.is_none());
        assert_eq!(vm.enemies[0].level, None);
        // e2 gets level & tier from presence fallback!
        assert_eq!(vm.enemies[1].level, Some(111));
        assert_eq!(vm.enemies[1].rank.tier, 16);
    }

    #[test]
    fn test_henrik_parsers_and_career_enrichment() {
        let h_mmr = json!({
            "status": 200,
            "data": {
                "current": {"tier": {"id": 18}, "rr": 44, "leaderboard_placement": null},
                "peak": {"tier": {"id": 21}},
                "seasonal": [
                    {"season": {"id": "act-cur"}, "wins": 15, "games": 25}
                ]
            }
        });
        let ext = parse_henrik_mmr_v3(&h_mmr, Some("act-cur")).unwrap();
        assert_eq!(ext.current_tier, Some(18));
        assert_eq!(ext.rr, Some(44));
        assert_eq!(ext.peak_tier, 21);
        assert_eq!(ext.win_rate, Some(60));
        let partial_riot = ExtendedStats {
            current_tier: Some(12),
            rr: Some(0),
            peak_tier: 0,
            peak_name: "Unranked".into(),
            games: None,
            wins: None,
            win_rate: None,
            leaderboard: None,
            win_streak: None,
        };
        let merged = merge_extended_stats(Some(partial_riot), Some(ext.clone())).unwrap();
        assert_eq!(merged.current_tier, Some(12));
        assert_eq!(merged.rr, Some(44));
        assert_eq!(merged.peak_tier, 21);
        assert_eq!(merged.games, Some(25));
        assert_eq!(merged.win_rate, Some(60));
        assert_eq!(
            parse_henrik_account_v2(&json!({"status": 200, "data": {"account_level": 245}})),
            Some(245)
        );

        let mut recent = vec![RecentMatchView {
            match_id: "m10".into(),
            map_id: "/Game/Maps/Juliett/Juliett".into(),
            map_name: "Sunset".into(),
            queue_name: "Competitive".into(),
            tier_after: 14,
            rank_after: "Gold 3".into(),
            rr_after: 68,
            rr_delta: 20,
            perf_bonus: 2,
            movement: "INCREASED".into(),
            ..Default::default()
        }];
        let details = HashMap::from([(
            "m10".into(),
            json!({
                "players": [{
                    "subject": "me",
                    "teamId": "Red",
                    "characterId": "ADD6443A-41BD-E414-F6AD-E58D267F4E95",
                    "stats": {"kills": 24, "deaths": 12, "assists": 6}
                }],
                "teams": [
                    {"teamId": "Red", "won": true, "roundsWon": 13},
                    {"teamId": "Blue", "won": false, "roundsWon": 7}
                ]
            }),
        )]);
        enrich_recent_matches_with_details(&mut recent, "me", &details, &AssetIndex::default());
        assert_eq!(recent[0].agent_name.as_deref(), Some("Jett"));
        assert_eq!(recent[0].kda_text.as_deref(), Some("24 / 12 / 6"));
        assert_eq!(recent[0].score_text.as_deref(), Some("13 - 7"));
        assert_eq!(recent[0].won, Some(true));
    }

    #[test]
    fn test_pregame_presences_bundle_pod_log_and_redaction() {
        assert_eq!(
            parse_game_pod(Some("aresriot.aws-rclusterprod-mum1-1.ap-gp-mumbai-1")).as_deref(),
            Some("mumbai")
        );
        let log = parse_shooter_log(
            "LogPlatform: CI server version: release-13.11-8-6022148\nhttps://glz-ap-1.ap.a.pvp.net",
        );
        assert_eq!(log.version.as_deref(), Some("release-13.11-shipping-8-6022148"));
        assert_eq!(log.region.as_deref(), Some("ap"));

        let priv_new = STANDARD
            .encode(r#"{"partyPresenceData":{"partyId":"P1"},"playerPresenceData":{"accountLevel":142,"competitiveTier":13}}"#)
            .trim_end_matches('=')
            .to_string();
        let (names, parties) = parse_presences(&json!({
            "presences": [
                {"product": "valorant", "puuid": "me", "game_name": "Naman", "game_tag": "IND", "private": priv_new},
                {"product": "valorant", "puuid": "p2", "game_name": "Friend", "game_tag": "01", "private": STANDARD.encode(r#"{"partyId":"P1","accountLevel":99}"#)},
                {"product": "league_of_legends", "puuid": "x", "game_name": "no", "game_tag": "no"}
            ]
        }));
        assert_eq!(parties.get("me").map(String::as_str), Some("P1"));
        assert_eq!(parties.get("p2").map(String::as_str), Some("P1"));
        assert!(!names.contains_key("x"));

        let redacted = redact_json(&json!({"AllMUCName": "x", "ConnectionDetails": {"ip": "1.2.3.4"}, "ok": 1}));
        assert_eq!(redacted, json!({"AllMUCName": "<redacted>", "ConnectionDetails": "<redacted>", "ok": 1}));
    }

    #[test]
    fn test_overhaul_scouting_halftime_comp_pings_store_and_scoreboard() {
        use crate::assets::ContentTierAsset;
        use crate::models::parse_rgba_hex;

        assert_eq!(parse_rgba_hex("d1548d33"), Some([0xd1, 0x54, 0x8d, 0x33]));
        assert_eq!(parse_rgba_hex("#ecbb55"), Some([0xec, 0xbb, 0x55, 0xff]));

        let h1 = compute_live_score_info("competitive", 7, 4);
        assert!(!h1.halftime_swapped);
        assert_eq!(h1.half_label, "1ST HALF");
        let h2 = compute_live_score_info("competitive", 7, 5);
        assert!(h2.halftime_swapped);
        assert_eq!(h2.half_label, "2ND HALF");
        let ot = compute_live_score_info("competitive", 12, 13);
        assert!(ot.is_overtime);
        assert!(ot.halftime_swapped);
        assert_eq!(ot.half_label, "OT");
        let dm = side_labels_for_match("deathmatch", Some("Red"), false, false);
        assert_eq!(dm, ("N/A".to_string(), "N/A".to_string()));

        let comp = compute_team_comp(&[
            PlayerRowView { agent_role: Some("Duelist".into()), ..Default::default() },
            PlayerRowView { agent_role: Some("Duelist".into()), ..Default::default() },
            PlayerRowView { agent_role: Some("Initiator".into()), ..Default::default() },
            PlayerRowView { agent_role: Some("Sentinel".into()), ..Default::default() },
        ]);
        assert_eq!(comp.duelists, 2);
        assert_eq!(comp.controllers, 0);
        assert_eq!(comp.missing_warnings, vec!["NO SMOKES".to_string()]);

        let party = json!({
            "Members": [{
                "Subject": "me",
                "Pings": [
                    {"GamePodID": "aresriot.aws-sgp1-1.ap-gp-singapore-1", "Ping": 58},
                    {"GamePodID": "aresriot.aws-mum1-1.ap-gp-mumbai-1", "Ping": 19},
                    {"GamePodID": "aresriot.aws-mum2-1.ap-gp-mumbai-2", "Ping": 25},
                    {"GamePodID": "bad-pod", "Ping": 0}
                ]
            }]
        });
        let pings = parse_party_pings(&party, "me");
        assert_eq!(pings.len(), 2);
        assert_eq!(pings[0].city, "mumbai");
        assert_eq!(pings[0].ping_ms, 19);
        assert_eq!(pings[1].city, "singapore");

        let mut assets = AssetIndex::default();
        let vandal = crate::models::WEAPON_VANDAL.to_string();
        assets.weapons.weapons.insert(
            vandal.clone(),
            WeaponMeta {
                uuid: vandal.clone(),
                name: "Vandal".into(),
                default_skin_uuid: "def".into(),
                default_icon_url: None,
                shop_cost: Some(2900),
            },
        );
        assets.content_tiers.insert(
            "ct-excl".into(),
            ContentTierAsset {
                dev_name: "Exclusive".into(),
                highlight_color: Some("f5955b33".into()),
            },
        );
        assets.weapons.skins.insert(
            "s-kuro".into(),
            SkinMeta {
                uuid: "s-kuro".into(),
                name: "Kuronami Vandal".into(),
                weapon_uuid: vandal,
                icon_url: Some("k.png".into()),
                is_default: false,
                content_tier_uuid: Some("ct-excl".into()),
            },
        );
        assets.weapons.level_to_skin.insert("lvl-1".into(), "s-kuro".into());

        let wallet = parse_wallet(
            &json!({"Balances": {
                "85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741": 1450,
                "e59aa87c-4cbf-517a-5983-6e81511be9b7": 120,
                "85ca954a-41f2-ce94-9b45-8ca3dd39a00d": 8200
            }}),
            &assets,
        )
        .unwrap();
        assert_eq!((wallet.vp, wallet.radianite, wallet.kingdom_credits), (1450, 120, 8200));

        let (store, rem) = parse_storefront(
            &json!({
                "SkinsPanelLayout": {
                    "SingleItemOffersRemainingDurationInSeconds": 3600,
                    "SingleItemStoreOffers": [{
                        "OfferID": "lvl-1",
                        "Cost": {"85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741": 2375}
                    }]
                }
            }),
            &assets,
        );
        assert_eq!(rem, Some(3600));
        assert_eq!(store[0].skin_name, "Kuronami Vandal");
        assert_eq!(store[0].vp_cost, 2375);
        assert_eq!(store[0].rarity_name.as_deref(), Some("Exclusive"));

        let mut matches = vec![RecentMatchView {
            match_id: "m-sb".into(),
            won: Some(true),
            ..Default::default()
        }];
        let details = HashMap::from([(
            "m-sb".into(),
            json!({
                "players": [
                    {"subject": "me", "gameName": "Outcast", "tagLine": "IND", "teamId": "Red", "characterId": "add6443a-41bd-e414-f6ad-e58d267f4e95", "competitiveTier": 14, "stats": {"score": 5000, "roundsPlayed": 20, "kills": 20, "deaths": 10, "assists": 4}},
                    {"subject": "e1", "gameName": "Enemy", "tagLine": "1", "teamId": "Blue", "characterId": "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc", "competitiveTier": 15, "stats": {"score": 3200, "roundsPlayed": 20, "kills": 14, "deaths": 16, "assists": 2}}
                ],
                "teams": [
                    {"teamId": "Red", "won": true, "roundsWon": 13},
                    {"teamId": "Blue", "won": false, "roundsWon": 7}
                ],
                "roundResults": [
                    {
                        "playerStats": [
                            {"subject": "me", "damage": [{"headshots": 2, "bodyshots": 6, "legshots": 0}], "kills": [{"killer": "me", "roundTime": 14500}]},
                            {"subject": "e1", "damage": [{"headshots": 1, "bodyshots": 3, "legshots": 0}], "kills": [{"killer": "e1", "roundTime": 22000}]}
                        ]
                    }
                ]
            }),
        )]);
        enrich_recent_matches_with_details(&mut matches, "me", &details, &assets);
        assert_eq!(matches[0].acs, Some(250));
        assert_eq!(matches[0].hs_pct, Some(25));
        let sb = matches[0].scoreboard.as_ref().unwrap();
        assert_eq!(sb.allies[0].first_bloods, 1);
        assert_eq!(sb.enemies[0].first_bloods, 0);
        let form = compute_career_form(&matches).unwrap();
        assert_eq!(form.streak_count, 1);
        assert_eq!(form.avg_acs, 250);
    }

    #[test]
    fn test_threats_comp_deep_telemetry_and_night_market() {
        use crate::assets::{MapAsset, SkinMeta, WeaponMeta};

        let smurf_row = PlayerRowView {
            level: Some(28),
            rank: RankView { tier: 15, name: "Platinum 1".into(), ..Default::default() },
            win_streak: Some(4),
            extended: Some(ExtendedStats {
                win_rate: Some(65),
                games: Some(12),
                peak_tier: 19,
                peak_name: "Diamond 2".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let badges = compute_threat_badges(&smurf_row);
        assert!(badges.iter().any(|b| b.code == "SMURF"));
        assert!(badges.iter().any(|b| b.code == "STREAK"));
        assert!(badges.iter().any(|b| b.code == "PEAK_GAP"));

        let comp = crate::meta::compute_smart_comp_suggestions(
            "/Game/Maps/Juliett/Juliett",
            &[PlayerRowView {
                agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()),
                agent_role: Some("Duelist".into()),
                lock_state: LockState::Locked,
                ..Default::default()
            }],
            Some(16.0),
            None,
        );
        assert_eq!(comp[0].role, "Controller");

        let mut assets = AssetIndex::default();
        assets.maps.insert(
            "/Game/Maps/Juliett/Juliett".into(),
            MapAsset {
                name: "Sunset".into(),
                x_multiplier: 7.8e-5,
                y_multiplier: -7.8e-5,
                x_scalar_to_add: 0.5,
                y_scalar_to_add: 0.515625,
                ..Default::default()
            },
        );
        let vandal = crate::models::WEAPON_VANDAL.to_string();
        assets.weapons.weapons.insert(
            vandal.clone(),
            WeaponMeta {
                uuid: vandal.clone(),
                name: "Vandal".into(),
                default_skin_uuid: "def".into(),
                default_icon_url: Some("vandal.png".into()),
                shop_cost: Some(2900),
            },
        );
        assets.weapons.skins.insert(
            "s1".into(),
            SkinMeta {
                uuid: "s1".into(),
                name: "Kuronami Vandal".into(),
                weapon_uuid: vandal.clone(),
                icon_url: Some("k.png".into()),
                is_default: false,
                content_tier_uuid: None,
            },
        );
        assets.weapons.level_to_skin.insert("l1".into(), "s1".into());

        let sf = parse_storefront_full(
            &json!({
                "BonusStore": {
                    "BonusStoreRemainingDurationInSeconds": 7200,
                    "BonusStoreOffers": [{
                        "Offer": {"OfferID": "l1", "Cost": {"85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741": 2375}},
                        "DiscountPercent": 40,
                        "DiscountCosts": {"85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741": 1425}
                    }]
                }
            }),
            &assets,
        );
        assert_eq!(sf.night_market.len(), 1);
        assert_eq!(sf.night_market[0].discount_pct, 40);
        assert_eq!(sf.night_market[0].discount_vp, 1425);

        let mut matches = vec![RecentMatchView {
            match_id: "m-deep".into(),
            map_id: "/Game/Maps/Juliett/Juliett".into(),
            won: Some(true),
            rr_delta: 22,
            ..Default::default()
        }];
        let details = HashMap::from([(
            "m-deep".into(),
            json!({
                "players": [
                    {"subject": "me", "gameName": "Outcast", "tagLine": "IND", "teamId": "Red", "characterId": "add6443a-41bd-e414-f6ad-e58d267f4e95", "competitiveTier": 14, "stats": {"score": 900, "roundsPlayed": 2, "kills": 3, "deaths": 1, "assists": 0}},
                    {"subject": "a2", "gameName": "Buddy", "tagLine": "1", "teamId": "Red", "characterId": "8e253930-4c05-31dd-1b6c-968525494517", "competitiveTier": 13, "stats": {"score": 300, "roundsPlayed": 2, "kills": 1, "deaths": 1, "assists": 0}},
                    {"subject": "e1", "gameName": "", "tagLine": "", "teamId": "Blue", "characterId": "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc", "competitiveTier": 15, "stats": {"score": 300, "roundsPlayed": 2, "kills": 1, "deaths": 2, "assists": 0}}
                ],
                "teams": [
                    {"teamId": "Red", "won": true, "roundsWon": 2},
                    {"teamId": "Blue", "won": false, "roundsWon": 0}
                ],
                "roundResults": [
                    {
                        "roundNum": 0,
                        "winningTeam": "Red",
                        "roundResultCode": "Eliminated",
                        "playerStats": [
                            {"subject": "me", "economy": {"loadoutValue": 4000, "weapon": vandal}, "damage": [{"damage": 160, "headshots": 1, "bodyshots": 0, "legshots": 0}], "kills": [{"killer": "me", "victim": "e1", "roundTime": 12000, "victimLocation": {"x": 0.0, "y": 0.0}, "playerLocations": [{"subject": "me", "location": {"x": 500.0, "y": 500.0}}]}]},
                            {"subject": "a2", "economy": {"loadoutValue": 4000}, "damage": [{"damage": 150, "headshots": 1, "bodyshots": 0, "legshots": 0}], "kills": [{"killer": "a2", "victim": "me", "roundTime": 10000}]},
                            {"subject": "e1", "economy": {"loadoutValue": 900}, "damage": []}
                        ]
                    },
                    {
                        "roundNum": 1,
                        "winningTeam": "Red",
                        "roundResultCode": "Bomb detonated",
                        "plantSite": "A",
                        "playerStats": [
                            {"subject": "me", "economy": {"loadoutValue": 4200, "weapon": vandal}, "damage": [{"damage": 300, "headshots": 2, "bodyshots": 0, "legshots": 0}], "kills": [{"killer": "me", "victim": "e1", "roundTime": 15000, "victimLocation": {"x": 2200.0, "y": -4800.0}}, {"killer": "me", "victim": "e1", "roundTime": 16000}, {"killer": "me", "victim": "e1", "roundTime": 17000}]},
                            {"subject": "a2", "economy": {"loadoutValue": 4200}, "damage": []},
                            {"subject": "e1", "economy": {"loadoutValue": 4100}, "damage": [], "kills": [{"killer": "e1", "victim": "a2", "roundTime": 8000}]}
                        ]
                    }
                ]
            }),
        )]);
        enrich_recent_matches_with_details(&mut matches, "me", &details, &assets);
        let sb = matches[0].scoreboard.as_ref().unwrap();
        assert_eq!(sb.allies[0].adr, 230);
        assert_eq!(sb.allies[0].kast_pct, 100);
        assert_eq!(sb.allies[0].multikills, 1);
        assert_eq!(sb.allies[0].best_multikill, 3);
        assert_eq!(sb.allies[0].clutches, 1);
        assert_eq!(sb.rounds.len(), 2);
        assert_eq!(sb.rounds[0].ally_buy_tier, "FULL");
        assert_eq!(sb.rounds[0].enemy_buy_tier, "ECO");
        assert_eq!(sb.rounds[1].plant_site.as_deref(), Some("A"));
        assert!(!sb.kill_pins.is_empty());
        assert_eq!(sb.enemies[0].name, "Reyna");
        assert!(sb.kill_pins.iter().all(|kp| !kp.killer_name.is_empty() && !kp.victim_name.is_empty()));

        let (sess, agents) = compute_session_and_mastery(&matches);
        assert_eq!(sess.unwrap().net_rr, 22);
        assert_eq!(agents[0].agent_name, "Jett");
    }

    #[test]
    fn test_mode_classification_and_nearest_callout() {
        let mut assets = AssetIndex::default();
        assets.maps.insert(
            "/Game/Maps/Juliett/Juliett".into(),
            crate::assets::MapAsset {
                name: "Sunset".into(),
                callouts: vec![
                    crate::assets::MapCalloutAsset {
                        region_name: "Main".into(),
                        super_region: "A".into(),
                        uv: [0.72, 0.58],
                    },
                    crate::assets::MapCalloutAsset {
                        region_name: "Market".into(),
                        super_region: "Mid".into(),
                        uv: [0.46, 0.44],
                    },
                ],
                ..Default::default()
            },
        );
        let c = assets
            .maps
            .get("/Game/Maps/Juliett/Juliett")
            .unwrap()
            .resolve_nearest_callout([0.71, 0.57]);
        assert_eq!(c.as_deref(), Some("A Main"));

        let range_json = json!({
            "MatchID": "range-1",
            "MapID": "/Game/Maps/Poveglia/Range",
            "ProvisioningFlow": "ShootingRange",
            "Players": [
                {"Subject": "me", "TeamID": "Blue", "CharacterID": "add6443a-41bd-e414-f6ad-e58d267f4e95", "PlayerIdentity": {"AccountLevel": 223}}
            ]
        });
        let range_vm = build_core_game_view_model(
            &range_json,
            "me",
            Some(("competitive", "COMPETITIVE", true)),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &assets,
            &ExtraPlayerSources::default(),
            false,
        );
        assert_eq!(range_vm.mode_kind, GameModeKind::ShootingRange);
        assert_eq!(range_vm.queue_name, "The Range");
        assert_eq!(range_vm.ally_side_label, "N/A");
        assert!(!range_vm.is_ranked);

        let dm_json = json!({
            "MatchID": "dm-1",
            "MapID": "/Game/Maps/Juliett/Juliett",
            "ModeID": "/Game/GameModes/Deathmatch/DeathmatchGameMode.DeathmatchGameMode_C",
            "Players": [
                {"Subject": "me", "TeamID": "me", "CharacterID": "add6443a-41bd-e414-f6ad-e58d267f4e95"},
                {"Subject": "p2", "TeamID": "p2", "CharacterID": "f94c3b30-42be-e959-889c-5aa313dba261"}
            ]
        });
        let dm_vm = build_core_game_view_model(
            &dm_json,
            "me",
            None,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &assets,
            &ExtraPlayerSources::default(),
            false,
        );
        assert_eq!(dm_vm.mode_kind, GameModeKind::Deathmatch);

        let tdm_json = json!({
            "MatchID": "tdm-1",
            "MapID": "/Game/Maps/HURM/HURM_Alley/HURM_Alley",
            "ModeID": "/Game/GameModes/HURM/HURMGameMode.HURMGameMode_C",
            "Players": [
                {"Subject": "me", "TeamID": "Blue", "CharacterID": "add6443a-41bd-e414-f6ad-e58d267f4e95"},
                {"Subject": "e1", "TeamID": "Red", "CharacterID": "f94c3b30-42be-e959-889c-5aa313dba261"}
            ]
        });
        let tdm_vm = build_core_game_view_model(
            &tdm_json,
            "me",
            None,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &assets,
            &ExtraPlayerSources::default(),
            false,
        );
        assert_eq!(tdm_vm.mode_kind, GameModeKind::TeamSkirmish);
    }
}
