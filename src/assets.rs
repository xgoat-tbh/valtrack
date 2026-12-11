use crate::models::app_data_dir;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::{GenericImageView, ImageEncoder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const VALORANT_API_BASE: &str = "https://valorant-api.com/v1";
const INDEX_TTL_SECS: u64 = 24 * 3600;
pub const ASSET_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AgentAsset {
    pub name: String,
    pub role: Option<String>,
    pub role_icon_url: Option<String>,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MapCalloutAsset {
    pub region_name: String,
    pub super_region: String,
    pub uv: [f32; 2],
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MapAsset {
    pub name: String,
    pub list_icon_url: Option<String>,
    pub splash_url: Option<String>,
    pub display_icon_url: Option<String>,
    pub x_multiplier: f64,
    pub y_multiplier: f64,
    pub x_scalar_to_add: f64,
    pub y_scalar_to_add: f64,
    pub callouts: Vec<MapCalloutAsset>,
}

impl MapAsset {
    /// Convert world-space coordinates (x, y) into normalized `[0.0, 1.0]` minimap UV space.
    pub fn world_to_uv(&self, x: f64, y: f64) -> Option<[f32; 2]> {
        if self.x_multiplier == 0.0 || self.y_multiplier == 0.0 {
            return None;
        }
        let u = (y * self.x_multiplier + self.x_scalar_to_add) as f32;
        let v = (x * self.y_multiplier + self.y_scalar_to_add) as f32;
        if u.is_finite()
            && v.is_finite()
            && (-0.05..=1.05).contains(&u)
            && (-0.05..=1.05).contains(&v)
        {
            Some([u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)])
        } else {
            None
        }
    }

    /// Resolve a minimap UV coordinate to the nearest official callout label.
    pub fn resolve_nearest_callout(&self, uv: [f32; 2]) -> Option<String> {
        let mut best: Option<(&MapCalloutAsset, f32)> = None;
        for c in &self.callouts {
            let du = uv[0] - c.uv[0];
            let dv = uv[1] - c.uv[1];
            let dist2 = du * du + dv * dv;
            if best.is_none_or(|(_, b)| dist2 < b) {
                best = Some((c, dist2));
            }
        }
        let (c, dist2) = best?;
        if dist2 > 0.08 {
            return None;
        }
        let super_already_present = !c.super_region.is_empty()
            && c.region_name
                .split_whitespace()
                .any(|w| w.eq_ignore_ascii_case(&c.super_region));
        if !c.super_region.is_empty()
            && !c.super_region.eq_ignore_ascii_case("None")
            && !super_already_present
        {
            Some(format!("{} {}", c.super_region, c.region_name))
        } else {
            Some(c.region_name.clone())
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TierAsset {
    pub name: String,
    pub icon_small: Option<String>,
    pub icon_large: Option<String>,
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ContentTierAsset {
    pub dev_name: String,
    pub highlight_color: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlayerCardAsset {
    pub small_art: Option<String>,
    pub wide_art: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CurrencyAsset {
    pub name: String,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct WeaponMeta {
    pub uuid: String,
    pub name: String,
    pub default_skin_uuid: String,
    pub default_icon_url: Option<String>,
    pub shop_cost: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SkinMeta {
    pub uuid: String,
    pub name: String,
    pub weapon_uuid: String,
    pub icon_url: Option<String>,
    pub is_default: bool,
    pub content_tier_uuid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ChromaLookup {
    pub skin_uuid: String,
    pub display_name: Option<String>,
    pub icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WeaponAssetIndex {
    pub weapons: HashMap<String, WeaponMeta>,
    pub skins: HashMap<String, SkinMeta>,
    pub chroma_to_skin: HashMap<String, ChromaLookup>,
    pub level_to_skin: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AssetIndex {
    pub schema_version: u32,
    pub version: Option<String>,
    pub fetched_at_unix: u64,
    pub active_season_id: Option<String>,
    pub agents: HashMap<String, AgentAsset>,
    pub maps: HashMap<String, MapAsset>,
    pub tiers: HashMap<u32, TierAsset>,
    pub weapons: WeaponAssetIndex,
    pub content_tiers: HashMap<String, ContentTierAsset>,
    pub playercards: HashMap<String, PlayerCardAsset>,
    pub playertitles: HashMap<String, String>,
    pub currencies: HashMap<String, CurrencyAsset>,
}

impl AssetIndex {
    pub fn cache_path() -> PathBuf {
        app_data_dir().join("cache").join("asset_index_v1.json")
    }

    pub fn icons_dir() -> PathBuf {
        app_data_dir().join("cache").join("icons")
    }

    pub fn load_cached() -> Option<Self> {
        let raw = fs::read_to_string(Self::cache_path()).ok()?;
        serde_json::from_str(&raw).ok()
    }

    pub fn save_cached(&self) {
        let path = Self::cache_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(self) {
            let _ = fs::write(path, json);
        }
    }

    pub fn is_stale(&self) -> bool {
        if self.schema_version < ASSET_SCHEMA_VERSION
            || self.agents.is_empty()
            || self.tiers.is_empty()
            || self.weapons.weapons.is_empty()
            || self.active_season_id.is_none()
            || self.content_tiers.is_empty()
            || self.playercards.is_empty()
            || self.currencies.is_empty()
        {
            return true;
        }
        let now = unix_now();
        now.saturating_sub(self.fetched_at_unix) > INDEX_TTL_SECS
    }

    pub fn download(client: &reqwest::blocking::Client) -> Result<Self, String> {
        let mut version: Option<String> = None;
        let mut agents_res: Result<Value, String> = Err("uninitialized".into());
        let mut maps_res: Result<Value, String> = Err("uninitialized".into());
        let mut tiers_res: Result<Value, String> = Err("uninitialized".into());
        let mut weapons_res: Result<Value, String> = Err("uninitialized".into());
        let mut seasons_val: Option<Value> = None;
        let mut content_tiers_val: Option<Value> = None;
        let mut playercards_val: Option<Value> = None;
        let mut playertitles_val: Option<Value> = None;
        let mut currencies_val: Option<Value> = None;

        std::thread::scope(|s| {
            let h_ver = s.spawn(|| {
                client
                    .get(format!("{VALORANT_API_BASE}/version"))
                    .timeout(Duration::from_secs(8))
                    .send()
                    .ok()
                    .and_then(|r| r.json::<Value>().ok())
                    .and_then(|v| {
                        v.get("data")?
                            .get("riotClientVersion")?
                            .as_str()
                            .map(str::to_string)
                    })
            });
            let h_agents = s.spawn(|| {
                get_json(client, &format!("{VALORANT_API_BASE}/agents?isPlayableCharacter=true"))
            });
            let h_maps = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/maps")));
            let h_tiers = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/competitivetiers")));
            let h_weapons = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/weapons")));
            let h_seasons = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/seasons")).ok());
            let h_ct = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/contenttiers")).ok());
            let h_cards = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/playercards")).ok());
            let h_titles = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/playertitles")).ok());
            let h_cur = s.spawn(|| get_json(client, &format!("{VALORANT_API_BASE}/currencies")).ok());

            version = h_ver.join().ok().flatten();
            agents_res = h_agents.join().unwrap_or_else(|_| Err("agents thread panicked".into()));
            maps_res = h_maps.join().unwrap_or_else(|_| Err("maps thread panicked".into()));
            tiers_res = h_tiers.join().unwrap_or_else(|_| Err("tiers thread panicked".into()));
            weapons_res = h_weapons.join().unwrap_or_else(|_| Err("weapons thread panicked".into()));
            seasons_val = h_seasons.join().ok().flatten();
            content_tiers_val = h_ct.join().ok().flatten();
            playercards_val = h_cards.join().ok().flatten();
            playertitles_val = h_titles.join().ok().flatten();
            currencies_val = h_cur.join().ok().flatten();
        });

        let agents_val = agents_res?;
        let maps_val = maps_res?;
        let tiers_val = tiers_res?;
        let weapons_val = weapons_res?;

        let now_iso = unix_to_iso_utc(unix_now());
        let active_season_id = seasons_val
            .as_ref()
            .and_then(|v| parse_active_season_json(v, &now_iso));

        let index = Self {
            schema_version: ASSET_SCHEMA_VERSION,
            version,
            fetched_at_unix: unix_now(),
            active_season_id,
            agents: parse_agents_json(&agents_val),
            maps: parse_maps_json(&maps_val),
            tiers: parse_tiers_json(&tiers_val),
            weapons: parse_weapons_json(&weapons_val),
            content_tiers: content_tiers_val
                .as_ref()
                .map(parse_content_tiers_json)
                .unwrap_or_default(),
            playercards: playercards_val
                .as_ref()
                .map(parse_playercards_json)
                .unwrap_or_default(),
            playertitles: playertitles_val
                .as_ref()
                .map(parse_playertitles_json)
                .unwrap_or_default(),
            currencies: currencies_val
                .as_ref()
                .map(parse_currencies_json)
                .unwrap_or_default(),
        };
        index.save_cached();
        Ok(index)
    }
}

fn get_json(client: &reqwest::blocking::Client, url: &str) -> Result<Value, String> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .map_err(|e| format!("GET {url} failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GET {url} returned HTTP {}", resp.status()));
    }
    resp.json::<Value>()
        .map_err(|e| format!("Invalid JSON from {url}: {e}"))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn unix_to_iso_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Howard Hinnant civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

pub fn parse_active_season_json(val: &Value, now_iso: &str) -> Option<String> {
    let arr = val.get("data").and_then(Value::as_array)?;
    let acts: Vec<&Value> = arr
        .iter()
        .filter(|s| s.get("type").and_then(Value::as_str) == Some("EAresSeasonType::Act"))
        .collect();

    if let Some(current) = acts.iter().find(|s| {
        let start = s.get("startTime").and_then(Value::as_str).unwrap_or("");
        let end = s.get("endTime").and_then(Value::as_str).unwrap_or("");
        !start.is_empty() && !end.is_empty() && start <= now_iso && now_iso <= end
    }) {
        return current
            .get("uuid")
            .and_then(Value::as_str)
            .map(|u| u.to_ascii_lowercase());
    }

    acts.iter()
        .filter(|s| {
            let start = s.get("startTime").and_then(Value::as_str).unwrap_or("");
            !start.is_empty() && start <= now_iso
        })
        .max_by_key(|s| s.get("startTime").and_then(Value::as_str).unwrap_or(""))
        .or_else(|| acts.last())
        .and_then(|s| s.get("uuid").and_then(Value::as_str))
        .map(|u| u.to_ascii_lowercase())
}

fn title_case(raw: &str) -> String {
    raw.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                None => String::new(),
                Some(c) => {
                    let first: String = c.to_uppercase().collect();
                    let rest: String = chars.as_str().to_lowercase();
                    format!("{first}{rest}")
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn parse_agents_json(val: &Value) -> HashMap<String, AgentAsset> {
    let mut out = HashMap::new();
    let Some(arr) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for a in arr {
        let Some(uuid) = a.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        let name = a
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_string();
        let role_obj = a.get("role");
        let role = role_obj
            .and_then(|r| r.get("displayName"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let role_icon_url = role_obj
            .and_then(|r| r.get("displayIcon"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let icon_url = a
            .get("displayIconSmall")
            .and_then(Value::as_str)
            .or_else(|| a.get("displayIcon").and_then(Value::as_str))
            .map(str::to_string);
        out.insert(
            uuid.to_ascii_lowercase(),
            AgentAsset {
                name,
                role,
                role_icon_url,
                icon_url,
            },
        );
    }
    out
}

pub fn parse_maps_json(val: &Value) -> HashMap<String, MapAsset> {
    let mut out = HashMap::new();
    let Some(arr) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for m in arr {
        let Some(map_url) = m.get("mapUrl").and_then(Value::as_str) else {
            continue;
        };
        let name = m
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("Unknown")
            .to_string();
        let list_icon_url = m
            .get("listViewIcon")
            .and_then(Value::as_str)
            .map(str::to_string);
        let splash_url = m.get("splash").and_then(Value::as_str).map(str::to_string);
        let display_icon_url = m
            .get("displayIcon")
            .and_then(Value::as_str)
            .map(str::to_string);
        let x_multiplier = m.get("xMultiplier").and_then(Value::as_f64).unwrap_or(0.0);
        let y_multiplier = m.get("yMultiplier").and_then(Value::as_f64).unwrap_or(0.0);
        let x_scalar_to_add = m
            .get("xScalarToAdd")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let y_scalar_to_add = m
            .get("yScalarToAdd")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);

        let mut asset = MapAsset {
            name,
            list_icon_url,
            splash_url,
            display_icon_url,
            x_multiplier,
            y_multiplier,
            x_scalar_to_add,
            y_scalar_to_add,
            callouts: Vec::new(),
        };
        if let Some(callouts) = m.get("callouts").and_then(Value::as_array) {
            for c in callouts {
                let Some(region_name) = c.get("regionName").and_then(Value::as_str) else {
                    continue;
                };
                let Some(loc) = c.get("location") else {
                    continue;
                };
                let (Some(wx), Some(wy)) = (
                    loc.get("x").and_then(Value::as_f64),
                    loc.get("y").and_then(Value::as_f64),
                ) else {
                    continue;
                };
                let Some(uv) = asset.world_to_uv(wx, wy) else {
                    continue;
                };
                let super_region = c
                    .get("superRegionName")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                asset.callouts.push(MapCalloutAsset {
                    region_name: region_name.to_string(),
                    super_region,
                    uv,
                });
            }
        }
        out.insert(map_url.to_string(), asset);
    }
    out
}

pub fn parse_tiers_json(val: &Value) -> HashMap<u32, TierAsset> {
    let mut out = HashMap::new();
    let Some(episodes) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for ep in episodes.iter().rev() {
        let Some(tiers) = ep.get("tiers").and_then(Value::as_array) else {
            continue;
        };
        let has_radiant = tiers.iter().any(|t| {
            t.get("tier").and_then(Value::as_u64) == Some(27)
                && t.get("smallIcon").and_then(Value::as_str).is_some()
        });
        if !has_radiant {
            continue;
        }
        for t in tiers {
            let Some(tier_num) = t.get("tier").and_then(Value::as_u64).map(|n| n as u32) else {
                continue;
            };
            let small = t.get("smallIcon").and_then(Value::as_str);
            if small.is_none() {
                continue;
            }
            let name = t
                .get("tierName")
                .and_then(Value::as_str)
                .map(title_case)
                .unwrap_or_else(|| "Unranked".to_string());
            let large = t
                .get("largeIcon")
                .and_then(Value::as_str)
                .map(str::to_string);
            let color = t.get("color").and_then(Value::as_str).map(str::to_string);
            out.insert(
                tier_num,
                TierAsset {
                    name,
                    icon_small: small.map(str::to_string),
                    icon_large: large,
                    color,
                },
            );
        }
        break;
    }
    out
}

pub fn parse_weapons_json(val: &Value) -> WeaponAssetIndex {
    let mut index = WeaponAssetIndex::default();
    let Some(weapons) = val.get("data").and_then(Value::as_array) else {
        return index;
    };
    for w in weapons {
        let Some(weapon_uuid_raw) = w.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        let weapon_uuid = weapon_uuid_raw.to_ascii_lowercase();
        let weapon_name = w
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("Weapon")
            .to_string();
        let default_skin_uuid = w
            .get("defaultSkinUuid")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let weapon_icon = w
            .get("displayIcon")
            .and_then(Value::as_str)
            .map(str::to_string);
        let shop_cost = w
            .get("shopData")
            .and_then(|s| s.get("cost"))
            .and_then(Value::as_u64)
            .map(|c| c as u32);

        index.weapons.insert(
            weapon_uuid.clone(),
            WeaponMeta {
                uuid: weapon_uuid.clone(),
                name: weapon_name,
                default_skin_uuid: default_skin_uuid.clone(),
                default_icon_url: weapon_icon.clone(),
                shop_cost,
            },
        );

        let Some(skins) = w.get("skins").and_then(Value::as_array) else {
            continue;
        };
        for s in skins {
            let Some(skin_uuid_raw) = s.get("uuid").and_then(Value::as_str) else {
                continue;
            };
            let skin_uuid = skin_uuid_raw.to_ascii_lowercase();
            let skin_name = s
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("Unknown Skin")
                .to_string();
            let is_default = !default_skin_uuid.is_empty() && skin_uuid == default_skin_uuid;
            let content_tier_uuid = s
                .get("contentTierUuid")
                .and_then(Value::as_str)
                .map(|u| u.to_ascii_lowercase());

            let levels = s.get("levels").and_then(Value::as_array);
            let chromas = s.get("chromas").and_then(Value::as_array);

            // Riot uses `/weaponskins/{default_uuid}/displayicon.png` for the `[X]` UI icon,
            // so Standard/default skins must prefer `/weapons/{weapon_uuid}/displayicon.png`.
            let mut best_icon = if is_default {
                weapon_icon.clone().or_else(|| {
                    chromas.and_then(|chrs| {
                        chrs.iter()
                            .find_map(|c| c.get("fullRender").and_then(Value::as_str))
                            .map(str::to_string)
                    })
                })
            } else {
                let mut ic = s
                    .get("displayIcon")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if ic.is_none()
                    && let Some(lvls) = levels
                {
                    ic = lvls
                        .iter()
                        .find_map(|l| l.get("displayIcon").and_then(Value::as_str))
                        .map(str::to_string);
                }
                if ic.is_none()
                    && let Some(chrs) = chromas
                {
                    ic = chrs
                        .iter()
                        .find_map(|c| {
                            c.get("displayIcon")
                                .and_then(Value::as_str)
                                .or_else(|| c.get("fullRender").and_then(Value::as_str))
                        })
                        .map(str::to_string);
                }
                ic.or_else(|| weapon_icon.clone())
            };
            if best_icon.is_none() {
                best_icon = weapon_icon.clone();
            }

            index.skins.insert(
                skin_uuid.clone(),
                SkinMeta {
                    uuid: skin_uuid.clone(),
                    name: skin_name,
                    weapon_uuid: weapon_uuid.clone(),
                    icon_url: best_icon,
                    is_default,
                    content_tier_uuid,
                },
            );

            if let Some(lvls) = levels {
                for l in lvls {
                    if let Some(luuid) = l.get("uuid").and_then(Value::as_str) {
                        index
                            .level_to_skin
                            .insert(luuid.to_ascii_lowercase(), skin_uuid.clone());
                    }
                }
            }
            if let Some(chrs) = chromas {
                for c in chrs {
                    if let Some(cuuid) = c.get("uuid").and_then(Value::as_str) {
                        let c_icon = c
                            .get("displayIcon")
                            .and_then(Value::as_str)
                            .or_else(|| c.get("fullRender").and_then(Value::as_str))
                            .map(str::to_string);
                        let c_name = c
                            .get("displayName")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        index.chroma_to_skin.insert(
                            cuuid.to_ascii_lowercase(),
                            ChromaLookup {
                                skin_uuid: skin_uuid.clone(),
                                display_name: c_name,
                                icon_url: c_icon,
                            },
                        );
                    }
                }
            }
        }
    }
    index
}

pub fn parse_content_tiers_json(val: &Value) -> HashMap<String, ContentTierAsset> {
    let mut out = HashMap::new();
    let Some(arr) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for t in arr {
        let Some(uuid) = t.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        let dev_name = t
            .get("devName")
            .and_then(Value::as_str)
            .unwrap_or("Standard")
            .to_string();
        let highlight_color = t
            .get("highlightColor")
            .and_then(Value::as_str)
            .map(str::to_string);
        out.insert(
            uuid.to_ascii_lowercase(),
            ContentTierAsset {
                dev_name,
                highlight_color,
            },
        );
    }
    out
}

pub fn parse_playercards_json(val: &Value) -> HashMap<String, PlayerCardAsset> {
    let mut out = HashMap::new();
    let Some(arr) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for c in arr {
        let Some(uuid) = c.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        let small_art = c
            .get("smallArt")
            .and_then(Value::as_str)
            .map(str::to_string);
        let wide_art = c
            .get("wideArt")
            .and_then(Value::as_str)
            .map(str::to_string);
        out.insert(
            uuid.to_ascii_lowercase(),
            PlayerCardAsset {
                small_art,
                wide_art,
            },
        );
    }
    out
}

pub fn parse_playertitles_json(val: &Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(arr) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for t in arr {
        let Some(uuid) = t.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        let title = t
            .get("titleText")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if title.is_empty() || title.eq_ignore_ascii_case("none") {
            continue;
        }
        out.insert(uuid.to_ascii_lowercase(), title.to_string());
    }
    out
}

pub fn parse_currencies_json(val: &Value) -> HashMap<String, CurrencyAsset> {
    let mut out = HashMap::new();
    let Some(arr) = val.get("data").and_then(Value::as_array) else {
        return out;
    };
    for c in arr {
        let Some(uuid) = c.get("uuid").and_then(Value::as_str) else {
            continue;
        };
        let name = c
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or("Currency")
            .to_string();
        let icon_url = c
            .get("displayIcon")
            .and_then(Value::as_str)
            .or_else(|| c.get("largeIcon").and_then(Value::as_str))
            .map(str::to_string);
        out.insert(
            uuid.to_ascii_lowercase(),
            CurrencyAsset { name, icon_url },
        );
    }
    out
}

fn fnv1a_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in input.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn normalize_icon_bucket(max_w: u32, max_h: u32) -> (u32, u32) {
    if max_w <= 128 && max_h <= 128 {
        (128, 128)
    } else if max_w <= 260 && max_h <= 140 {
        (260, 128)
    } else {
        (max_w.clamp(128, 1280), max_h.clamp(128, 720))
    }
}

pub fn is_allowed_valorant_asset_url(url: &str) -> bool {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("https://media.valorant-api.com/") {
        !rest.is_empty()
            && !rest.contains('@')
            && !rest.contains("..")
            && !rest.chars().any(|c| c.is_whitespace() || c.is_control())
    } else {
        false
    }
}

/// Fetches, downscales when oversized once into `%LOCALAPPDATA%\ValTrack\cache\icons\`,
/// and returns PNG bytes so the WebView renders icons instantaneously without bloating tiny Web PNGs.
pub fn fetch_or_load_png_bytes(
    client: &reqwest::blocking::Client,
    icons_dir: &Path,
    url: &str,
    max_w: u32,
    max_h: u32,
) -> Option<Vec<u8>> {
    if !is_allowed_valorant_asset_url(url) {
        return None;
    }
    let (bw, bh) = normalize_icon_bucket(max_w, max_h);
    let key = format!("{url}@{bw}x{bh}");
    let cache_file = icons_dir.join(format!("{}.png", fnv1a_hex(&key)));
    if let Ok(bytes) = fs::read(&cache_file)
        && !bytes.is_empty()
    {
        return Some(bytes);
    }

    let mut resp_opt = None;
    for attempt in 0..2 {
        let timeout_secs = if attempt == 0 { 10 } else { 15 };
        if let Ok(r) = client
            .get(url)
            .timeout(Duration::from_secs(timeout_secs))
            .send()
            && r.status().is_success()
        {
            resp_opt = Some(r);
            break;
        }
    }
    let resp = resp_opt?;
    let raw_bytes = resp.bytes().ok()?;
    if raw_bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let png_bytes: Vec<u8> = if raw_bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && raw_bytes.len() <= 56_000
    {
        raw_bytes.to_vec()
    } else {
        let dyn_img = image::load_from_memory(&raw_bytes).ok()?;
        let (w, h) = dyn_img.dimensions();
        let resized = if w > bw || h > bh {
            dyn_img.resize(bw, bh, FilterType::Triangle)
        } else if raw_bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let b = raw_bytes.to_vec();
            let _ = fs::create_dir_all(icons_dir);
            let _ = fs::write(&cache_file, &b);
            return Some(b);
        } else {
            dyn_img
        };

        let rgba = resized.to_rgba8();
        let (rw, rh) = rgba.dimensions();
        let mut out = Vec::new();
        let enc = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, PngFilter::Sub);
        if enc
            .write_image(&rgba, rw, rh, image::ExtendedColorType::Rgba8)
            .is_err()
            || out.is_empty()
        {
            return None;
        }
        out
    };

    let _ = fs::create_dir_all(icons_dir);
    let tmp = icons_dir.join(format!(
        "{}.{:?}.tmp",
        fnv1a_hex(&key),
        std::thread::current().id()
    ));
    if fs::write(&tmp, &png_bytes).is_ok() {
        let _ = fs::rename(&tmp, &cache_file);
    }

    Some(png_bytes)
}

/// Silently pre-warms frequently displayed agent and rank icons onto disk in parallel.
pub fn prewarm_core_icons(
    client: &reqwest::blocking::Client,
    assets: &AssetIndex,
    icons_dir: &Path,
) {
    let mut urls: Vec<String> = Vec::new();
    for agent in assets.agents.values() {
        if let Some(ref url) = agent.icon_url {
            urls.push(url.clone());
        }
        if let Some(ref url) = agent.role_icon_url {
            urls.push(url.clone());
        }
    }
    for tier in assets.tiers.values() {
        if let Some(ref url) = tier.icon_small {
            urls.push(url.clone());
        }
        if let Some(ref url) = tier.icon_large {
            urls.push(url.clone());
        }
    }
    for cur in assets.currencies.values() {
        if let Some(ref url) = cur.icon_url {
            urls.push(url.clone());
        }
    }
    let chunk_size = (urls.len() / 4).max(1);
    std::thread::scope(|s| {
        for chunk in urls.chunks(chunk_size) {
            s.spawn(move || {
                for url in chunk {
                    let key = format!("{url}@128x128");
                    let cache_file = icons_dir.join(format!("{}.png", fnv1a_hex(&key)));
                    if cache_file.exists() {
                        continue;
                    }
                    let _ = fetch_or_load_png_bytes(client, icons_dir, url, 128, 128);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_asset_parsers_agents_maps_tiers_weapons() {
        let agents = parse_agents_json(&json!({
            "data": [{
                "uuid": "ABC",
                "displayName": "X",
                "displayIcon": "i",
                "displayIconSmall": "s",
                "role": {"displayName": "Duelist"}
            }]
        }));
        assert_eq!(agents["abc"].role.as_deref(), Some("Duelist"));
        assert_eq!(agents["abc"].icon_url.as_deref(), Some("s"));

        let maps = parse_maps_json(&json!({
            "data": [{
                "mapUrl": "/Game/Maps/Juliett/Juliett",
                "displayName": "Sunset",
                "listViewIcon": "list.png",
                "splash": "splash.png",
                "displayIcon": "radar.png",
                "xMultiplier": 7.8e-5,
                "yMultiplier": -7.8e-5,
                "xScalarToAdd": 0.5,
                "yScalarToAdd": 0.515625,
                "callouts": [{
                    "regionName": "B Boba",
                    "superRegionName": "B",
                    "location": {"x": 2200.0, "y": -4800.0, "z": -200.0}
                }]
            }]
        }));
        let sun = &maps["/Game/Maps/Juliett/Juliett"];
        assert_eq!(sun.name, "Sunset");
        assert_eq!(sun.display_icon_url.as_deref(), Some("radar.png"));
        assert_eq!(sun.callouts.len(), 1);
        assert_eq!(sun.callouts[0].region_name, "B Boba");
        assert!((sun.callouts[0].uv[0] - 0.1256).abs() < 0.01);
        assert!((sun.callouts[0].uv[1] - 0.3440).abs() < 0.01);

        let tiers = parse_tiers_json(&json!({
            "data": [
                {"tiers": [{"tier": 27, "tierName": "RADIANT", "smallIcon": "old"}]},
                {"tiers": [
                    {"tier": 3, "tierName": "IRON 1", "smallIcon": "i1"},
                    {"tier": 27, "tierName": "RADIANT", "smallIcon": "r27", "largeIcon": "R27"},
                    {"tier": 1, "tierName": "Unused1", "smallIcon": null}
                ]}
            ]
        }));
        assert_eq!(tiers[&27].icon_small.as_deref(), Some("r27"));
        assert!(!tiers.contains_key(&1));
        assert_eq!(tiers[&3].name, "Iron 1");

        let weapons = parse_weapons_json(&json!({
            "data": [{
                "uuid": "W1",
                "displayName": "Vandal",
                "defaultSkinUuid": "DEF",
                "displayIcon": "w1.png",
                "skins": [
                    {
                        "uuid": "DEF",
                        "displayName": "Standard Vandal",
                        "displayIcon": "placeholder_x.png",
                        "levels": [{"uuid": "L1", "displayIcon": null}],
                        "chromas": [{"uuid": "C1", "displayIcon": null, "fullRender": "full_def.png"}]
                    },
                    {
                        "uuid": "S1",
                        "displayName": "Kuronami Vandal",
                        "displayIcon": null,
                        "levels": [{"uuid": "L2", "displayIcon": "lvl2.png"}],
                        "chromas": [{"uuid": "C2", "displayName": "Kuronami Vandal (White)", "displayIcon": "c2.png"}]
                    }
                ]
            }]
        }));
        assert!(weapons.skins["def"].is_default);
        assert_eq!(weapons.skins["def"].icon_url.as_deref(), Some("w1.png"));
        assert!(!weapons.skins["s1"].is_default);
        assert_eq!(weapons.skins["s1"].icon_url.as_deref(), Some("lvl2.png"));
        assert_eq!(weapons.level_to_skin["l2"], "s1");
        assert_eq!(weapons.chroma_to_skin["c2"].icon_url.as_deref(), Some("c2.png"));

        let seasons = json!({
            "data": [
                {"uuid": "ERA-1", "type": "EAresSeasonType::Era", "startTime": "2026-01-01T00:00:00Z", "endTime": "2027-01-01T00:00:00Z"},
                {"uuid": "ACT-OLD", "type": "EAresSeasonType::Act", "startTime": "2026-08-01T00:00:00Z", "endTime": "2026-10-12T00:00:00Z"},
                {"uuid": "ACT-CUR", "type": "EAresSeasonType::Act", "startTime": "2026-10-13T00:00:00Z", "endTime": "2027-01-05T00:00:00Z"},
                {"uuid": "ACT-FUT", "type": "EAresSeasonType::Act", "startTime": "2027-01-06T00:00:00Z", "endTime": "2027-03-01T00:00:00Z"}
            ]
        });
        assert_eq!(
            parse_active_season_json(&seasons, "2026-12-08T11:00:00Z").as_deref(),
            Some("act-cur")
        );

        let ct = parse_content_tiers_json(&json!({
            "data": [{"uuid": "E046854E", "devName": "Exclusive", "highlightColor": "f5955b33"}]
        }));
        assert_eq!(ct["e046854e"].dev_name, "Exclusive");
        assert_eq!(ct["e046854e"].highlight_color.as_deref(), Some("f5955b33"));

        let cards = parse_playercards_json(&json!({
            "data": [{"uuid": "CARD-1", "smallArt": "sm.png", "wideArt": "wd.png"}]
        }));
        assert_eq!(cards["card-1"].wide_art.as_deref(), Some("wd.png"));

        let titles = parse_playertitles_json(&json!({
            "data": [
                {"uuid": "T1", "titleText": "None"},
                {"uuid": "T2", "titleText": "Radiant Genius"}
            ]
        }));
        assert!(!titles.contains_key("t1"));
        assert_eq!(titles.get("t2").map(String::as_str), Some("Radiant Genius"));

        let cur = parse_currencies_json(&json!({
            "data": [{"uuid": "85AD13F7", "displayName": "VP", "displayIcon": "vp.png"}]
        }));
        assert_eq!(cur["85ad13f7"].icon_url.as_deref(), Some("vp.png"));
    }

    #[test]
    fn test_is_allowed_valorant_asset_url() {
        assert!(is_allowed_valorant_asset_url(
            "https://media.valorant-api.com/agents/117ed9e3-49f3-6512-3ccf-0cada7e3823b/displayicon.png"
        ));
        assert!(!is_allowed_valorant_asset_url(
            "http://media.valorant-api.com/agents/icon.png"
        ));
        assert!(!is_allowed_valorant_asset_url(
            "https://media.valorant-api.com@evil.com/x.png"
        ));
        assert!(!is_allowed_valorant_asset_url(
            "https://media.valorant-api.com/../secret.png"
        ));
        assert!(!is_allowed_valorant_asset_url(
            "https://evil.example.com/x.png"
        ));
    }
}
