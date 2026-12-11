use crate::models::{EncounterSummary, PostMatchPlayerStat, app_data_dir};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};

const MAX_PROCESSED_MATCHES: usize = 250;

fn load_json_or_default<T: DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => T::default(),
    }
}

fn save_json_atomic<T: Serialize>(path: &Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(json) = serde_json::to_string_pretty(value) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, &json).is_ok() {
        let _ = fs::remove_file(path);
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::write(path, json);
            let _ = fs::remove_file(&tmp);
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EncounterDb {
    pub entries: HashMap<String, EncounterSummary>,
    pub processed_match_ids: VecDeque<String>,
}

impl EncounterDb {
    pub fn path() -> PathBuf {
        app_data_dir().join("encounters.json")
    }

    pub fn load() -> Self {
        load_json_or_default(&Self::path())
    }

    pub fn save(&self) {
        save_json_atomic(&Self::path(), self);
    }

    pub fn get(&self, puuid: &str) -> Option<&EncounterSummary> {
        self.entries.get(&puuid.to_ascii_lowercase())
    }

    /// Record teammates and opponents from a completed match scoreboard exactly once.
    pub fn ingest_match(
        &mut self,
        match_id: &str,
        my_puuid: &str,
        won: Option<bool>,
        allies: &[PostMatchPlayerStat],
        enemies: &[PostMatchPlayerStat],
        now_unix: u64,
    ) -> bool {
        if match_id.is_empty() || (allies.is_empty() && enemies.is_empty()) {
            return false;
        }
        if self.processed_match_ids.iter().any(|id| id == match_id) {
            return false;
        }
        let my_lower = my_puuid.to_ascii_lowercase();
        let did_win = won == Some(true);

        for p in allies {
            let key = p.puuid.to_ascii_lowercase();
            if key.is_empty() || key == my_lower {
                continue;
            }
            let e = self.entries.entry(key).or_default();
            e.times_with = e.times_with.saturating_add(1);
            if did_win {
                e.wins_with = e.wins_with.saturating_add(1);
            }
            e.last_seen_unix = e.last_seen_unix.max(now_unix);
            if let Some(ref ag) = p.agent_name {
                e.last_agent = Some(ag.clone());
            }
        }

        for p in enemies {
            let key = p.puuid.to_ascii_lowercase();
            if key.is_empty() || key == my_lower {
                continue;
            }
            let e = self.entries.entry(key).or_default();
            e.times_against = e.times_against.saturating_add(1);
            if did_win {
                e.wins_against = e.wins_against.saturating_add(1);
            }
            e.last_seen_unix = e.last_seen_unix.max(now_unix);
            if let Some(ref ag) = p.agent_name {
                e.last_agent = Some(ag.clone());
            }
        }

        self.processed_match_ids.push_back(match_id.to_string());
        while self.processed_match_ids.len() > MAX_PROCESSED_MATCHES {
            self.processed_match_ids.pop_front();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_encounter_db_dedup() {
        let mut db = EncounterDb::default();
        let allies = vec![
            PostMatchPlayerStat {
                puuid: "me".into(),
                is_me: true,
                agent_name: Some("Jett".into()),
                ..Default::default()
            },
            PostMatchPlayerStat {
                puuid: "ally-1".into(),
                is_me: false,
                agent_name: Some("Omen".into()),
                ..Default::default()
            },
        ];
        let enemies = vec![PostMatchPlayerStat {
            puuid: "enemy-1".into(),
            is_me: false,
            agent_name: Some("Sova".into()),
            ..Default::default()
        }];

        assert!(db.ingest_match("m1", "me", Some(true), &allies, &enemies, 100));
        assert!(!db.ingest_match("m1", "me", Some(true), &allies, &enemies, 105));
        assert_eq!(db.get("ally-1").unwrap().times_with, 1);
        assert_eq!(db.get("ally-1").unwrap().wins_with, 1);
        assert_eq!(db.get("enemy-1").unwrap().times_against, 1);
        assert_eq!(db.get("enemy-1").unwrap().wins_against, 1);
    }
}
