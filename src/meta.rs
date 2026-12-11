use crate::assets::AssetIndex;
use crate::models::{CompSuggestion, LockState, PlayerRowView, TeamCompSummary, app_data_dir, resolve_map_fallback};
use crate::parsers::compute_team_comp;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const META_CACHE_TTL_SECS: u64 = 24 * 3600;
const META_CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSubRole {
    WallSmoke,
    OrbSmoke,
    Recon,
    FlashInit,
    BreachInit,
    TripAnchor,
    TurretAnchor,
    DiveEntry,
    DashEntry,
    FlexDuelist,
}

#[derive(Debug, Clone, Copy)]
pub struct AgentMetaSpec {
    pub slug: &'static str,
    pub uuid: &'static str,
    pub name: &'static str,
    pub role: &'static str,
    pub sub_role: AgentSubRole,
}

pub const ALL_AGENTS: &[AgentMetaSpec] = &[
    AgentMetaSpec { slug: "omen", uuid: "8e253930-4c05-31dd-1b6c-968525494517", name: "Omen", role: "Controller", sub_role: AgentSubRole::OrbSmoke },
    AgentMetaSpec { slug: "clove", uuid: "1dbf2edd-4729-0984-3115-daa5eed44993", name: "Clove", role: "Controller", sub_role: AgentSubRole::OrbSmoke },
    AgentMetaSpec { slug: "viper", uuid: "707eab51-4836-f488-046a-cda6bf494859", name: "Viper", role: "Controller", sub_role: AgentSubRole::WallSmoke },
    AgentMetaSpec { slug: "brimstone", uuid: "9f0d8ba9-4140-b941-57d3-a7ad57c6b417", name: "Brimstone", role: "Controller", sub_role: AgentSubRole::OrbSmoke },
    AgentMetaSpec { slug: "astra", uuid: "41fb69c1-4189-7b37-f117-bcaf1e96f1bf", name: "Astra", role: "Controller", sub_role: AgentSubRole::OrbSmoke },
    AgentMetaSpec { slug: "harbor", uuid: "95b78ed7-4637-86d9-7e41-71ba8c293152", name: "Harbor", role: "Controller", sub_role: AgentSubRole::WallSmoke },
    AgentMetaSpec { slug: "miks", uuid: "7c8a4701-4de6-9355-b254-e09bc2a34b72", name: "Miks", role: "Controller", sub_role: AgentSubRole::OrbSmoke },
    AgentMetaSpec { slug: "sova", uuid: "320b2a48-4d9b-a075-30f1-1f93a9b638fa", name: "Sova", role: "Initiator", sub_role: AgentSubRole::Recon },
    AgentMetaSpec { slug: "fade", uuid: "dade69b4-4f5a-8528-247b-219e5a1facd6", name: "Fade", role: "Initiator", sub_role: AgentSubRole::Recon },
    AgentMetaSpec { slug: "skye", uuid: "6f2a04ca-43e0-be17-7f36-b3908627744d", name: "Skye", role: "Initiator", sub_role: AgentSubRole::FlashInit },
    AgentMetaSpec { slug: "breach", uuid: "5f8d3a7f-467b-97f3-062c-13acf203c006", name: "Breach", role: "Initiator", sub_role: AgentSubRole::BreachInit },
    AgentMetaSpec { slug: "kayo", uuid: "601dbbe7-43ce-be57-2a40-4abd24953621", name: "KAY/O", role: "Initiator", sub_role: AgentSubRole::FlashInit },
    AgentMetaSpec { slug: "gekko", uuid: "e370fa57-4757-3604-3648-499e1f642d3f", name: "Gekko", role: "Initiator", sub_role: AgentSubRole::FlashInit },
    AgentMetaSpec { slug: "tejo", uuid: "b444168c-4e35-8076-db47-ef9bf368f384", name: "Tejo", role: "Initiator", sub_role: AgentSubRole::BreachInit },
    AgentMetaSpec { slug: "cypher", uuid: "117ed9e3-49f3-6512-3ccf-0cada7e3823b", name: "Cypher", role: "Sentinel", sub_role: AgentSubRole::TripAnchor },
    AgentMetaSpec { slug: "killjoy", uuid: "1e58de9c-4950-5125-93e9-a0aee9f98746", name: "Killjoy", role: "Sentinel", sub_role: AgentSubRole::TurretAnchor },
    AgentMetaSpec { slug: "vyse", uuid: "efba5359-4016-a1e5-7626-b1ae76895940", name: "Vyse", role: "Sentinel", sub_role: AgentSubRole::TripAnchor },
    AgentMetaSpec { slug: "deadlock", uuid: "cc8b64c8-4b25-4ff9-6e7f-37b4da43d235", name: "Deadlock", role: "Sentinel", sub_role: AgentSubRole::TurretAnchor },
    AgentMetaSpec { slug: "chamber", uuid: "22697a3d-45bf-8dd7-4fec-84a9e28c69d7", name: "Chamber", role: "Sentinel", sub_role: AgentSubRole::TripAnchor },
    AgentMetaSpec { slug: "sage", uuid: "569fdd95-4d10-43ab-ca70-79becc718b46", name: "Sage", role: "Sentinel", sub_role: AgentSubRole::TurretAnchor },
    AgentMetaSpec { slug: "veto", uuid: "92eeef5d-43b5-1d4a-8d03-b3927a09034b", name: "Veto", role: "Sentinel", sub_role: AgentSubRole::TripAnchor },
    AgentMetaSpec { slug: "jett", uuid: "add6443a-41bd-e414-f6ad-e58d267f4e95", name: "Jett", role: "Duelist", sub_role: AgentSubRole::DashEntry },
    AgentMetaSpec { slug: "raze", uuid: "f94c3b30-42be-e959-889c-5aa313dba261", name: "Raze", role: "Duelist", sub_role: AgentSubRole::DiveEntry },
    AgentMetaSpec { slug: "neon", uuid: "bb2a4828-46eb-8cd1-e765-15848195d751", name: "Neon", role: "Duelist", sub_role: AgentSubRole::DiveEntry },
    AgentMetaSpec { slug: "yoru", uuid: "7f94d92c-4234-0a36-9646-3a87eb8b5c89", name: "Yoru", role: "Duelist", sub_role: AgentSubRole::DashEntry },
    AgentMetaSpec { slug: "waylay", uuid: "df1cb487-4902-002e-5c17-d28e83e78588", name: "Waylay", role: "Duelist", sub_role: AgentSubRole::DiveEntry },
    AgentMetaSpec { slug: "reyna", uuid: "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc", name: "Reyna", role: "Duelist", sub_role: AgentSubRole::FlexDuelist },
    AgentMetaSpec { slug: "iso", uuid: "0e38b510-41a8-5780-5e8f-568b2a4f2d6c", name: "Iso", role: "Duelist", sub_role: AgentSubRole::FlexDuelist },
    AgentMetaSpec { slug: "phoenix", uuid: "eb93336a-449b-9c1b-0a54-a891f7921d69", name: "Phoenix", role: "Duelist", sub_role: AgentSubRole::FlexDuelist },
    AgentMetaSpec { slug: "hush", uuid: "ddd5a15c-4fbe-42fa-3789-11a55ca5ee04", name: "Hush", role: "Duelist", sub_role: AgentSubRole::FlexDuelist },
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MapAgentStat {
    pub slug: String,
    pub pick_pct: f32,
    pub sample_matches: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MetaIndex {
    pub version: u32,
    pub fetched_at_unix: u64,
    pub source_summary: String,
    /// Map display name lowercase -> (agent slug -> aggregated pick pct [0..100]).
    pub map_picks: HashMap<String, HashMap<String, MapAgentStat>>,
}

fn cache_path() -> PathBuf {
    app_data_dir().join("cache").join("meta_cache_v1.json")
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl MetaIndex {
    pub fn load_cached() -> Option<Self> {
        let raw = fs::read_to_string(cache_path()).ok()?;
        let parsed: Self = serde_json::from_str(&raw).ok()?;
        if parsed.version != META_CACHE_VERSION {
            return None;
        }
        Some(parsed)
    }

    pub fn is_fresh(&self) -> bool {
        self.version == META_CACHE_VERSION
            && !self.map_picks.is_empty()
            && now_unix().saturating_sub(self.fetched_at_unix) < META_CACHE_TTL_SECS
    }

    pub fn save(&self) {
        let p = cache_path();
        if let Some(dir) = p.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let tmp = p.with_extension("json.tmp");
        if let Ok(text) = serde_json::to_string_pretty(self)
            && fs::write(&tmp, text).is_ok()
        {
            let _ = fs::rename(&tmp, &p);
        }
    }
}

/// Fetches recent Tier-1 / VCT events from VLR and aggregates match-weighted pick rates per map.
pub fn refresh_meta_index() -> Result<MetaIndex, String> {
    let client = Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("ValTrack/0.2")
        .build()
        .map_err(|e| e.to_string())?;

    let mut event_ids: Vec<(String, String)> = Vec::new();
    if let Ok(resp) = client.get("https://www.vlr.gg/events/?tier=60").send()
        && let Ok(html) = resp.text()
    {
        for id in extract_event_links(&html) {
            if !event_ids.iter().any(|(x, _)| x == &id.0) {
                event_ids.push(id);
                if event_ids.len() >= 6 {
                    break;
                }
            }
        }
    }
    if event_ids.is_empty() {
        event_ids.push(("3251".into(), "VLR Invitational".into()));
    }

    let mut acc: HashMap<String, HashMap<String, (f32, u32)>> = HashMap::new();
    let mut parsed_events = 0usize;
    for (eid, _) in event_ids.iter().take(5) {
        let url = format!("https://www.vlr.gg/event/agents/{eid}");
        let Ok(resp) = client.get(&url).send() else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(html) = resp.text() else {
            continue;
        };
        let rows = parse_vlr_event_agents_html(&html);
        if rows.is_empty() {
            continue;
        }
        parsed_events += 1;
        for (map_name, matches, picks) in rows {
            let w = matches.max(1);
            let entry = acc.entry(map_name.to_ascii_lowercase()).or_default();
            for (slug, pct) in picks {
                let st = entry.entry(slug).or_insert((0.0, 0));
                st.0 += pct * w as f32;
                st.1 += w;
            }
        }
    }

    if acc.is_empty() {
        return Err("No VLR map pick data reachable".into());
    }

    let mut map_picks: HashMap<String, HashMap<String, MapAgentStat>> = HashMap::new();
    for (map_key, agents) in acc {
        let mut inner = HashMap::new();
        for (slug, (weighted, total_matches)) in agents {
            if total_matches > 0 {
                inner.insert(
                    slug.clone(),
                    MapAgentStat {
                        slug,
                        pick_pct: (weighted / total_matches as f32).clamp(0.0, 100.0),
                        sample_matches: total_matches,
                    },
                );
            }
        }
        map_picks.insert(map_key, inner);
    }

    Ok(MetaIndex {
        version: META_CACHE_VERSION,
        fetched_at_unix: now_unix(),
        source_summary: format!("VLR Tier-1 Meta ({parsed_events} events)"),
        map_picks,
    })
}

fn extract_event_links(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let needle = "href=\"/event/";
    let mut rest = html;
    while let Some(idx) = rest.find(needle) {
        let after = &rest[idx + needle.len()..];
        let Some(end) = after.find('"') else {
            break;
        };
        let path = &after[..end];
        if let Some((id_part, slug_part)) = path.split_once('/')
            && !id_part.is_empty()
            && id_part.chars().all(|c| c.is_ascii_digit())
            && !slug_part.starts_with("stats")
            && !slug_part.starts_with("matches")
            && !slug_part.starts_with("agents")
        {
            out.push((id_part.to_string(), slug_part.to_string()));
        }
        rest = &after[end..];
    }
    out
}

/// Parses `<table class="wf-table ...">` on `www.vlr.gg/event/agents/{id}` into
/// `(MapName, MatchCount, Vec<(AgentSlug, PickPct)>)`.
pub fn parse_vlr_event_agents_html(html: &str) -> Vec<(String, u32, Vec<(String, f32)>)> {
    let Some(tbl_start) = html.find("wf-table") else {
        return Vec::new();
    };
    let after_cls = &html[tbl_start..];
    let Some(tbl_end) = after_cls.find("</table>") else {
        return Vec::new();
    };
    let tbl = &after_cls[..tbl_end];

    let mut rows = Vec::new();
    let mut trs = tbl.split("<tr");
    let _ = trs.next();
    let Some(header_tr) = trs.next() else {
        return Vec::new();
    };
    let agent_cols = extract_agent_slugs_from_header(header_tr);
    if agent_cols.is_empty() {
        return Vec::new();
    }

    for tr in trs {
        let cells = extract_td_texts(tr);
        if cells.len() < 4 + agent_cols.len() {
            continue;
        }
        let map_raw = clean_map_cell(&cells[0]);
        if map_raw.is_empty() {
            continue;
        }
        let matches: u32 = cells[1].trim().parse().unwrap_or(0);
        if matches == 0 {
            continue;
        }
        let mut picks = Vec::with_capacity(agent_cols.len());
        for (i, slug) in agent_cols.iter().enumerate() {
            let txt = cells[4 + i].trim().trim_end_matches('%');
            let pct: f32 = txt.parse().unwrap_or(0.0);
            picks.push((slug.clone(), pct));
        }
        rows.push((map_raw, matches, picks));
    }

    rows
}

fn extract_agent_slugs_from_header(tr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let needle = "/img/vlr/game/agents/";
    let mut rest = tr;
    while let Some(idx) = rest.find(needle) {
        let after = &rest[idx + needle.len()..];
        let Some(end) = after.find(".png") else {
            break;
        };
        let slug = after[..end].trim().to_ascii_lowercase();
        if !slug.is_empty() {
            out.push(slug);
        }
        rest = &after[end + 4..];
    }
    out
}

fn extract_td_texts(tr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = tr;
    while let Some(start) = rest.find("<td") {
        let after_td = &rest[start..];
        let Some(gt) = after_td.find('>') else {
            break;
        };
        let body = &after_td[gt + 1..];
        let Some(end) = body.find("</td>") else {
            break;
        };
        out.push(strip_html_tags(&body[..end]));
        rest = &body[end + 5..];
    }
    out
}

fn strip_html_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_map_cell(cell: &str) -> String {
    let tokens: Vec<&str> = cell.split_whitespace().collect();
    if tokens.is_empty() {
        return String::new();
    }
    // VLR renders "H  Haven" (icon letter + full name)
    let cand = if tokens.len() >= 2 && tokens[0].len() == 1 {
        tokens[1]
    } else {
        tokens[0]
    };
    cand.trim().to_string()
}

fn normalized_map_key(map_id_or_name: &str) -> String {
    let resolved = if map_id_or_name.starts_with('/') {
        resolve_map_fallback(map_id_or_name)
    } else {
        map_id_or_name.trim().to_string()
    };
    resolved.to_ascii_lowercase()
}

/// Built-in map-specific meta weights calibrated by ranked/pro map geometry.
fn prior_score_and_reason(map_key: &str, slug: &str) -> (f32, &'static str) {
    match (map_key, slug) {
        // ASCENT: Classic Jett + Sova + KAYO + Omen + Killjoy core
        ("ascent", "killjoy") => (88.0, "Dominates A/B site lock & post-plant"),
        ("ascent", "sova") => (90.0, "Top wallbang darts into B Main & A Main"),
        ("ascent", "omen") => (86.0, "Fast A Heaven/Tree + Mid Market smokes"),
        ("ascent", "kayo") => (80.0, "Knife clears A/B rushes & disables KJ"),
        ("ascent", "jett") => (84.0, "Strongest OP angle & entry dash on A/Mid"),
        ("ascent", "clove") => (72.0, "High solo-queue smoke flex + duel tempo"),

        // BIND: Brimstone + Raze + Skye + Viper + Cypher (zero mid -> tight chokes)
        ("bind", "brimstone") => (92.0, "Best 3-smoke execs + B default post-plant"),
        ("bind", "raze") => (90.0, "Satchel entry & Hookah/Lamps paint shells"),
        ("bind", "skye") => (85.0, "Regenerating Hookah/Shower info flashes"),
        ("bind", "viper") => (80.0, "Meta secondary wall across Showers & B Long"),
        ("bind", "cypher") => (82.0, "Global flank watch + unbreakable Hookah/A wires"),
        ("bind", "gekko") => (77.0, "Strong Wingman plant pressure on tight sites"),

        // SPLIT: Vertical chokes -> Raze + Omen + Viper + Skye + Cypher/Sage
        ("split", "raze") => (94.0, "Premier tight-choke entry & Mid Mail control"),
        ("split", "omen") => (88.0, "One-ways on A Ramps, Mid Vents & B Main"),
        ("split", "viper") => (83.0, "Strong mid-round lurk wall & B site stall"),
        ("split", "cypher") => (86.0, "Locks B Garage & A Ramps simultaneously"),
        ("split", "sage") => (78.0, "Meta Mid Tube barrier + safe B/A plants"),
        ("split", "breach") => (79.0, "Clears narrow Ramps, Mail & Hell corners"),

        // HAVEN: 3 sites -> Omen + Sova + Breach + Cypher + Jett/Neon
        ("haven", "omen") => (90.0, "Fastest global smokes across A, B & C"),
        ("haven", "sova") => (88.0, "C Long & A Lobby early recon domination"),
        ("haven", "breach") => (84.0, "Essential A Lobby & Garage stun combos"),
        ("haven", "cypher") => (85.0, "Watches 3-lane Garage/A flank alone"),
        ("haven", "jett") => (83.0, "C Long & A Short Operator space creator"),
        ("haven", "neon") => (80.0, "Fast rotates between 3 widely spread sites"),

        // LOTUS: 3 big rotating sites -> Omen + Viper + Fade + Raze + Killjoy/Neon
        ("lotus", "fade") => (90.0, "Prowlers + rooftop Haunt clear A Rubble/C Mound"),
        ("lotus", "viper") => (86.0, "Strongest double-smoke B/C/A Link lurk denial"),
        ("lotus", "raze") => (88.0, "Best A Rubble fight utility & Mound entry"),
        ("lotus", "killjoy") => (83.0, "C Site lockdown & B Door passive info"),
        ("lotus", "neon") => (82.0, "Abuses fast A-to-C Lotus rotations"),
        ("lotus", "omen") => (87.0, "Global flash/paranoia through Mound & A Main"),

        // SUNSET: Cypher + Omen + Neon/Raze + Sova/Fade + Breach
        ("sunset", "cypher") => (94.0, "Unbreakable B Main & Mid Tiles anchor value"),
        ("sunset", "breach") => (85.0, "Devastating stun/aftershock down B Main & Elbow"),
        ("sunset", "neon") => (86.0, "Dominates fast Mid Top & B Market tempo"),
        ("sunset", "raze") => (84.0, "Clears A Elbow close pockets & B Main spam"),
        ("sunset", "omen") => (87.0, "Fast A Alley/Link & B Market smokes"),
        ("sunset", "sova") => (83.0, "Strong A Main bounce darts & B spam recon"),

        // ICEBOX: Long sightlines -> Viper + Sova + Jett + Killjoy + KAYO/Harbor
        ("icebox", "viper") => (96.0, "Mandatory wall for A Maze & B Green sightlines"),
        ("icebox", "sova") => (89.0, "Top B Snowman & A Rafters recon coverage"),
        ("icebox", "killjoy") => (87.0, "Kitchen/Mid tube info & A site anchor"),
        ("icebox", "jett") => (85.0, "Vertical Rafters & Yellow OP mobility"),
        ("icebox", "harbor") => (80.0, "Paired wall smokes make B/Mid execs safe"),
        ("icebox", "gekko") => (79.0, "Safe Wingman plant behind B Yellow / A box"),

        // BREEZE: Wide open lanes -> Viper + Sova + Jett/Yoru + Cypher + KAYO
        ("breeze", "viper") => (96.0, "Essential Pyramid wall & Hall/Mid sight cut"),
        ("breeze", "sova") => (91.0, "Double-bounce Pyramids recon & Elbow scan"),
        ("breeze", "cypher") => (84.0, "Huge Tube & Mid nest trip coverage"),
        ("breeze", "jett") => (86.0, "Premier A/Mid Operator duel dominance"),
        ("breeze", "yoru") => (83.0, "Unmatched fast rotates & Mid flash TP"),
        ("breeze", "kayo") => (78.0, "Huge open-sky pop flashes on A & B hits"),

        // PEARL: Astra + Viper + Fade + Killjoy + Neon/Yoru
        ("pearl", "astra") => (91.0, "Dominates B Long sightlines & fast Mid pull"),
        ("pearl", "fade") => (86.0, "Strong B Ramp & A Art close clear"),
        ("pearl", "viper") => (84.0, "B Link / Secret lurk control & pit post-plant"),
        ("pearl", "killjoy") => (85.0, "Best A Art & B Ramp passive anchor setup"),
        ("pearl", "neon") => (84.0, "Abuses long B Ramp / Mid Connector tempo"),
        ("pearl", "yoru") => (81.0, "Fast A-to-B TP pressure across huge lanes"),

        // FRACTURE: Dual spawns -> Brimstone + Breach + Raze + Cypher + Tejo/Fade
        ("fracture", "brimstone") => (92.0, "Best fast-drop exec smokes across 4 chokes"),
        ("fracture", "breach") => (93.0, "Best Dish/Arcade pincer flash + Fault Line"),
        ("fracture", "raze") => (88.0, "Double satchel B Generator / A Rope crunch"),
        ("fracture", "cypher") => (84.0, "Watches back-stab flanks on both spawns"),
        ("fracture", "tejo") => (81.0, "Strong Guided Salvo clearing A/B pockets"),
        ("fracture", "fade") => (79.0, "Fast rooftop Dish & B Tower info clear"),

        // ABYSS: Long drops -> Astra/Omen + Sova + Yoru/Jett + Cypher
        ("abyss", "sova") => (91.0, "Full A Security & B Tower wallbang scans"),
        ("abyss", "astra") => (88.0, "Global B Danger & A Vent smoke flexibility"),
        ("abyss", "cypher") => (86.0, "Locks A Vent/Mid & denies late Lurks"),
        ("abyss", "yoru") => (84.0, "Cross-map gatecrash rotates on huge lanes"),
        ("abyss", "omen") => (85.0, "Teleport crosses A/B chokes & drops cleanly"),
        ("abyss", "jett") => (82.0, "Updraft verticality & strong Mid Operator lanes"),

        // CORRODE: Multi-elevation lanes -> Fade + Omen + Neon/Hush + Vyse/Veto
        ("corrode", "fade") => (88.0, "Strong Crane/Elbow & Mid Window recon"),
        ("corrode", "vyse") => (87.0, "High choke stall down B Arch & A Link"),
        ("corrode", "neon") => (86.0, "Fast Mid Bottom to Tower flank splits"),
        ("corrode", "omen") => (86.0, "Vertical A Crane / B Tower one-ways"),
        ("corrode", "hush") => (83.0, "Disrupts Mid Window duels & fast rotates"),
        ("corrode", "viper") => (81.0, "Splits A Yard / B Site angles cleanly"),

        // SUMMIT: Mid Fountain/Art splits -> Omen/Miks + Sova/Skye + Waylay/Raze + Cypher
        ("summit", "skye") => (87.0, "Strong B Gym & Mid Fountain flash info"),
        ("summit", "miks") => (84.0, "Balanced Mid Window & B Tower smoke control"),
        ("summit", "waylay") => (86.0, "Fast entry across Art & Mid Bend chokes"),
        ("summit", "cypher") => (85.0, "Locks Cave & Drop rotators reliably"),
        ("summit", "omen") => (85.0, "Global Art & Drop sightline denial"),
        ("summit", "sova") => (84.0, "Scans deep B Drop & A Cave angles"),

        // Role baseline defaults so any agent gets ranked-appropriate fallback score
        (_, "clove") => (74.0, "Aggressive post-death smoke utility"),
        (_, "omen") => (73.0, "Flexible global dome smokes & Paranoia"),
        (_, "viper") => (64.0, "Site wall & post-plant delay"),
        (_, "sova") => (70.0, "Reliable dart recon utility"),
        (_, "fade") => (68.0, "Close clear Prowlers + Haunt"),
        (_, "cypher") => (71.0, "Global trip flank security"),
        (_, "killjoy") => (68.0, "Consistent site anchor & Lockdown"),
        (_, "jett") => (69.0, "Strong entry dash & sniper space"),
        (_, "raze") => (67.0, "Space clearing Grenade & Boombot"),
        (_, "neon") => (65.0, "High tempo fast rotates & stun"),
        (_, "breach") => (62.0, "Anti-OP stuns & execute flashes"),
        (_, "skye") => (66.0, "Flexible team flashes + info"),
        (_, "brimstone") => (62.0, "Three rapid execute smokes"),
        (_, "vyse") => (66.0, "Choke thorn stall + wall isolation"),
        (_, "gekko") => (64.0, "Reclaimable Wingman & Dizzy flashes"),
        (_, "waylay") => (66.0, "Explosive dive spacing"),
        (_, "iso") => (61.0, "Strong 1v1 vulnerable & shield duel"),
        (_, "reyna") => (60.0, "Ranked duel sustain & snowball"),
        (_, "tejo") => (63.0, "Pocket-clearing explosive Salvo"),
        (_, "hush") => (62.0, "Mid-tempo stealth skirmish threat"),
        (_, "miks") => (62.0, "Versatile hybrid controller support"),
        (_, "veto") => (62.0, "Targeted site anchor & deny"),
        _ => (52.0, "Situational flex utility"),
    }
}

fn elo_modifier(avg_tier: Option<f64>, spec: &AgentMetaSpec, map_key: &str) -> f32 {
    let tier = avg_tier.unwrap_or(14.0); // default ~Gold 3
    if tier <= 14.0 {
        // Iron-Gold: favor reliable self-sufficient smokes & simple utility
        match spec.slug {
            "clove" => 11.0,
            "reyna" => 7.0,
            "brimstone" => 4.0,
            "astra" | "harbor" => -7.0,
            "yoru" => -5.0,
            _ => 0.0,
        }
    } else if tier >= 21.0 {
        // Ascendant-Radiant: double-controller walls, Yoru/Astra/Breach coordination shine
        match spec.slug {
            "yoru" => 7.0,
            "viper" if matches!(map_key, "lotus" | "bind" | "split" | "icebox" | "breeze" | "pearl") => 7.0,
            "astra" if matches!(map_key, "pearl" | "abyss" | "split") => 6.0,
            "breach" if matches!(map_key, "fracture" | "haven" | "sunset") => 5.0,
            "reyna" => -8.0,
            _ => 0.0,
        }
    } else {
        match spec.slug {
            "clove" => 4.0,
            _ => 0.0,
        }
    }
}

fn synergy_multiplier(
    spec: &AgentMetaSpec,
    map_key: &str,
    comp: &TeamCompSummary,
    picked_slugs: &HashSet<&str>,
) -> f32 {
    let double_ctrl_map = matches!(
        map_key,
        "bind" | "lotus" | "icebox" | "breeze" | "split" | "pearl"
    );
    let mut bonus = 0.0;

    match spec.role {
        "Controller" => {
            if comp.controllers == 0 {
                bonus += 42.0;
                // Mandatory wall maps boost Viper heavily when team has 0 smokers
                if matches!(map_key, "icebox" | "breeze") && spec.sub_role == AgentSubRole::WallSmoke {
                    bonus += 18.0;
                }
            } else if comp.controllers == 1
                && double_ctrl_map
                && spec.sub_role == AgentSubRole::WallSmoke
                && !picked_slugs.contains("viper")
            {
                // Encourage orb+wall combo on double-controller maps
                bonus += 16.0;
            } else {
                bonus -= 28.0;
            }
        }
        "Initiator" => {
            if comp.initiators == 0 {
                bonus += 34.0;
                if matches!(map_key, "ascent" | "icebox" | "breeze" | "abyss" | "haven")
                    && spec.sub_role == AgentSubRole::Recon
                {
                    bonus += 8.0;
                }
            } else if comp.initiators == 1 {
                bonus += 6.0;
            } else {
                bonus -= 22.0;
            }
        }
        "Sentinel" => {
            if comp.sentinels == 0 {
                bonus += 30.0;
            } else {
                bonus -= 26.0;
            }
        }
        "Duelist" => {
            if comp.duelists == 0 {
                bonus += 32.0;
            } else if comp.duelists == 1 {
                bonus += 8.0;
            } else {
                bonus -= 30.0;
            }
        }
        _ => {}
    }

    // Specific pro-tested duo synergies
    if picked_slugs.contains("jett") && matches!(spec.slug, "sova" | "kayo" | "omen") {
        bonus += 6.0;
    }
    if picked_slugs.contains("raze") && matches!(spec.slug, "breach" | "fade" | "skye" | "brimstone") {
        bonus += 6.0;
    }
    if picked_slugs.contains("neon") && matches!(spec.slug, "breach" | "cypher" | "fade") {
        bonus += 6.0;
    }
    if picked_slugs.contains("viper") && matches!(spec.slug, "omen" | "brimstone" | "astra") && double_ctrl_map {
        bonus += 5.0;
    }

    bonus
}

/// Computes up to 3 context-aware, map-distinct agent suggestions combining
/// live/cached VLR Tier-1 map pick-rates, ranked elo adjustments, and teammate lock synergy.
pub fn compute_smart_comp_suggestions(
    map_id: &str,
    allies: &[PlayerRowView],
    avg_tier: Option<f64>,
    meta: Option<&MetaIndex>,
) -> Vec<CompSuggestion> {
    let comp = compute_team_comp(allies);
    let picked_ids: HashSet<String> = allies
        .iter()
        .filter_map(|r| r.agent_id.as_ref().map(|s| s.to_ascii_lowercase()))
        .collect();
    if allies.len() >= 5
        && allies
            .iter()
            .all(|r| r.lock_state == LockState::Locked && r.agent_id.is_some())
    {
        return Vec::new();
    }

    let picked_slugs: HashSet<&'static str> = ALL_AGENTS
        .iter()
        .filter(|a| picked_ids.contains(a.uuid))
        .map(|a| a.slug)
        .collect();

    let map_key = normalized_map_key(map_id);
    let map_title = resolve_map_fallback(map_id);
    let live_map = meta.and_then(|m| m.map_picks.get(&map_key));

    let mut scored: Vec<(f32, &AgentMetaSpec, Option<f32>, &'static str)> = ALL_AGENTS
        .iter()
        .filter(|spec| !picked_ids.contains(spec.uuid))
        .map(|spec| {
            let (prior, why) = prior_score_and_reason(&map_key, spec.slug);
            let live_pct = live_map.and_then(|lm| lm.get(spec.slug)).map(|st| st.pick_pct);
            let base = match live_pct {
                Some(pct) => pct * 0.58 + prior * 0.42,
                None => prior,
            };
            let total = base + elo_modifier(avg_tier, spec, &map_key) + synergy_multiplier(spec, &map_key, &comp, &picked_slugs);
            (total, spec, live_pct, why)
        })
        .collect();

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    // Return top 3 picks across diverse roles when possible
    let mut out = Vec::new();
    let mut seen_roles: HashSet<&'static str> = HashSet::new();
    for pass in [true, false] {
        for &(_, spec, live_pct, why) in &scored {
            if out.len() >= 3 {
                break;
            }
            if out.iter().any(|x: &CompSuggestion| x.agent_id == spec.uuid) {
                continue;
            }
            if pass && seen_roles.contains(spec.role) {
                continue;
            }
            seen_roles.insert(spec.role);
            let meta_tag = match live_pct {
                Some(pct) if pct >= 15.0 => format!("{} {:.0}% VCT • {}", map_title, pct, why),
                _ => format!("{} Meta • {}", map_title, why),
            };
            out.push(CompSuggestion {
                agent_id: spec.uuid.to_string(),
                agent_name: spec.name.to_string(),
                role: spec.role.to_string(),
                reason: meta_tag,
            });
        }
    }

    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapAgentTierEntry {
    pub agent_id: String,
    pub agent_name: String,
    pub role: String,
    pub agent_img_url: Option<String>,
    pub pick_pct: Option<f32>,
    pub meta_score: u32,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapMetaEntry {
    pub map_id: String,
    pub map_name: String,
    pub splash_url: Option<String>,
    pub list_url: Option<String>,
    pub radar_url: Option<String>,
    pub source_tag: String,
    pub top_agents: Vec<MapAgentTierEntry>,
}

const STANDARD_MAPS: &[(&str, &str)] = &[
    ("/Game/Maps/Ascent/Ascent", "Ascent"),
    ("/Game/Maps/Duality/Duality", "Bind"),
    ("/Game/Maps/Bonsai/Bonsai", "Split"),
    ("/Game/Maps/Triad/Triad", "Haven"),
    ("/Game/Maps/Jam/Jam", "Lotus"),
    ("/Game/Maps/Juliett/Juliett", "Sunset"),
    ("/Game/Maps/Infinity/Infinity", "Abyss"),
    ("/Game/Maps/Port/Port", "Icebox"),
    ("/Game/Maps/Foxtrot/Foxtrot", "Breeze"),
    ("/Game/Maps/Pitt/Pitt", "Pearl"),
    ("/Game/Maps/Canyon/Canyon", "Fracture"),
    ("/Game/Maps/Rook/Rook", "Corrode"),
    ("/Game/Maps/Plummet/Plummet", "Summit"),
];

pub fn build_map_meta_catalog(
    assets: &AssetIndex,
    meta: Option<&MetaIndex>,
) -> Vec<MapMetaEntry> {
    let mut out = Vec::with_capacity(STANDARD_MAPS.len());
    for &(map_id, map_name) in STANDARD_MAPS {
        let map_key = map_name.to_ascii_lowercase();
        let ma = assets.maps.get(map_id);
        let live_map = meta.and_then(|m| m.map_picks.get(&map_key));

        let mut ranked: Vec<(f32, &AgentMetaSpec, Option<f32>, &'static str)> = ALL_AGENTS
            .iter()
            .map(|spec| {
                let (prior, why) = prior_score_and_reason(&map_key, spec.slug);
                let live_pct = live_map.and_then(|lm| lm.get(spec.slug)).map(|st| st.pick_pct);
                let score = match live_pct {
                    Some(pct) => pct * 0.58 + prior * 0.42,
                    None => prior,
                };
                (score, spec, live_pct, why)
            })
            .collect();
        ranked.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

        let top_agents = ranked
            .into_iter()
            .take(8)
            .map(|(score, spec, live_pct, why)| MapAgentTierEntry {
                agent_id: spec.uuid.to_string(),
                agent_name: spec.name.to_string(),
                role: spec.role.to_string(),
                agent_img_url: assets
                    .agents
                    .get(spec.uuid)
                    .and_then(|a| a.icon_url.clone())
                    .or_else(|| {
                        Some(format!(
                            "https://media.valorant-api.com/agents/{}/displayicon.png",
                            spec.uuid
                        ))
                    }),
                pick_pct: live_pct,
                meta_score: score.round().clamp(1.0, 99.0) as u32,
                note: why.to_string(),
            })
            .collect();

        out.push(MapMetaEntry {
            map_id: map_id.to_string(),
            map_name: ma.map(|m| m.name.clone()).unwrap_or_else(|| map_name.to_string()),
            splash_url: ma.and_then(|m| m.splash_url.clone()),
            list_url: ma.and_then(|m| m.list_icon_url.clone()),
            radar_url: ma.and_then(|m| m.display_icon_url.clone()),
            source_tag: if live_map.is_some() {
                "VLR + Tactical Matrix".into()
            } else {
                "Calibrated Map Matrix".into()
            },
            top_agents,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vlr_html_parser_and_map_diverse_suggestions() {
        let html = r#"
        <table class="wf-table mod-agents">
          <tr>
            <th>Map</th><th>#</th><th>ATK</th><th>DEF</th>
            <th><img src="/img/vlr/game/agents/viper.png"></th>
            <th><img src="/img/vlr/game/agents/omen.png"></th>
            <th><img src="/img/vlr/game/agents/brimstone.png"></th>
            <th><img src="/img/vlr/game/agents/sova.png"></th>
          </tr>
          <tr>
            <td>I Icebox</td><td>12</td><td>51%</td><td>49%</td>
            <td>100%</td><td>8%</td><td>0%</td><td>92%</td>
          </tr>
          <tr>
            <td>B Bind</td><td>10</td><td>47%</td><td>53%</td>
            <td>80%</td><td>10%</td><td>90%</td><td>10%</td>
          </tr>
        </table>"#;

        let rows = parse_vlr_event_agents_html(html);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, "Icebox");
        assert_eq!(rows[0].1, 12);
        assert_eq!(rows[0].2[0], ("viper".into(), 100.0));
        assert_eq!(rows[1].0, "Bind");
        assert_eq!(rows[1].2[2], ("brimstone".into(), 90.0));

        let bind_picks = compute_smart_comp_suggestions(
            "/Game/Maps/Duality/Duality",
            &[PlayerRowView {
                agent_id: Some("a3bfb853-43b2-7238-a4f1-ad90e9e46bcc".into()),
                agent_role: Some("Duelist".into()),
                lock_state: LockState::Locked,
                ..Default::default()
            }],
            Some(22.0),
            None,
        );
        let icebox_picks = compute_smart_comp_suggestions(
            "/Game/Maps/Port/Port",
            &[PlayerRowView {
                agent_id: Some("add6443a-41bd-e414-f6ad-e58d267f4e95".into()),
                agent_role: Some("Duelist".into()),
                lock_state: LockState::Locked,
                ..Default::default()
            }],
            Some(22.0),
            None,
        );
        assert_eq!(bind_picks[0].agent_name, "Brimstone");
        assert_eq!(icebox_picks[0].agent_name, "Viper");
        assert_ne!(bind_picks[0].agent_name, icebox_picks[0].agent_name);
    }
}
