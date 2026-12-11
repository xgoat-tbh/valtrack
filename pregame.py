#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
VALORANT Agent Select Companion  -  REFERENCE DATA LAYER  (read-only boilerplate)
=================================================================================
This file is the *spec you can run*. It is meant to be PORTED to the final fast stack
(Rust core + light UI, see ANTIGRAVITY_PROMPT.md) and used afterwards as the oracle for
golden tests (`--selftest`, `--json`, `--capture`).

WHAT IT DOES (allies + your own session only)
    * Detects Agent Select (pre-game) and shows: map, queue, STARTING SIDE (attack/defense),
      server, phase timer, and for each ALLY: agent, lock state, RANK, account level, party stack.
    * Optional "extended" stats per ally (RR, peak rank, win rate) - OFF by default, see POLICY.
    * Says "In active match" / "In menu" otherwise. No enemy data is ever read or shown.

RUN
    pip install requests
    python valorant_agentselect_boilerplate.py              # live console dashboard
    python valorant_agentselect_boilerplate.py --json       # one JSON view-model per change (NDJSON)
    python valorant_agentselect_boilerplate.py --capture    # save REDACTED raw payloads to ./captures
    python valorant_agentselect_boilerplate.py --assets     # download + summarise agent/map/rank asset index
    python valorant_agentselect_boilerplate.py --selftest   # offline tests, no Riot client needed
    python valorant_agentselect_boilerplate.py --once       # single poll, then exit
    python valorant_agentselect_boilerplate.py --extended   # enable RR / peak / win-rate (see POLICY)

-------------------------------------------------------------------------------
POLICY (hard rules, keep them in the port)
-------------------------------------------------------------------------------
 1. READ-ONLY. Only HTTP GET is ever sent. No lock-in / dodge / select / any write endpoint.
 2. ALLIES ONLY. `EnemyTeam` is never read. No in-match advice. Riot's third-party-app guidance
    says tools should not expose intentionally obfuscated info or draw conclusions for you
    during gameplay.
 3. RESPECT PRIVACY FLAGS. If an ally has `Incognito` set, their name is NOT shown. If
    `HideAccountLevel` is set, their level is NOT shown. If MMR says `IsActRankBadgeHidden`,
    their extended stats are NOT shown.
 4. CURRENT RANK is already visible to you in the client at Agent Select. RR / peak / win rate are
    NOT, so they sit behind EXTENDED_STATS (default False). You decide; it is an unofficial gray
    area either way. This whole approach (lockfile + GLZ) is the unofficial route.
 5. Never store/log tokens. Never touch the VALORANT process (no hooks, injection, memory reads,
    screen capture). The UI must be a normal separate window.

-------------------------------------------------------------------------------
ENDPOINT CATALOG        [DOCS] = checked against valapidocs.techchrism.me on 2026-12-08
                        [UNVERIFIED] = recalled / inferred - test live (use --capture)
-------------------------------------------------------------------------------
 LOCAL (https://127.0.0.1:{port}, Basic riot:{lockfile password}, self-signed cert)
   GET /entitlements/v1/token              -> accessToken, token (entitlements JWT), subject (puuid)   [DOCS]
   GET /chat/v5/participants               -> participants[{puuid, game_name, game_tag, cid, ...}]     [DOCS]
        Names of everyone in your active chat rooms (party + pre-game team chat). GET, no PUT needed.
   GET /chat/v4/presences                  -> presences[{puuid, game_name, game_tag, private(b64 JSON)}][DOCS]
        Docs describe it as *friends'* activity. Whether non-friend teammates appear is [UNVERIFIED];
        premade-stack detection therefore degrades gracefully (see detect_parties).
   GET /product-session/v1/external-sessions -> client version / launch args fallback                  [UNVERIFIED shape]
 GLZ (https://glz-{region}-1.{shard}.a.pvp.net) + 4 Riot headers
   GET /pregame/v1/players/{puuid}         -> {MatchID}; 404 = not in Agent Select                     [DOCS]
   GET /pregame/v1/matches/{MatchID}       -> full Agent Select state (field list below)               [DOCS]
   GET /core-game/v1/players/{puuid}       -> 200 = in a match (we only read "is it 200?")             [DOCS]
 PD (https://pd.{shard}.a.pvp.net) + 4 Riot headers
   GET /mmr/v1/players/{puuid}             -> QueueSkills.competitive.SeasonalInfoBySeasonID, ...      [DOCS]
 THIRD-PARTY (public, not Riot): https://valorant-api.com   (agents, maps, competitive tiers, version)
 Riot headers: Authorization: Bearer {accessToken} | X-Riot-Entitlements-JWT: {token}
               X-Riot-ClientVersion | X-Riot-ClientPlatform (static base64, see CLIENT_PLATFORM)
 Region -> shard: na/latam/br -> na | eu -> eu | ap -> ap | kr -> kr | (pbe -> pbe)                     [DOCS]

-------------------------------------------------------------------------------
EVERYTHING USEFUL IN THE PRE-GAME MATCH PAYLOAD                                                          [DOCS]
-------------------------------------------------------------------------------
 ID, Version, PregameState ("character_select_active" | "provisioned"), LastUpdated,
 MapID, QueueID, Mode, IsRanked, ProvisioningFlowID ("Matchmaking" | "CustomGame"),
 GamePodID (which datacenter), PhaseTimeRemainingNS, StepTimeRemainingNS,
 MapSelectPool / BannedMapIDs / CastedVotes / MapSelectSteps / MapSelectStep (map-vote modes),
 Team1, AllyTeam{TeamID: "Blue"|"Red"|<string>, Players[]}, EnemyTeam (IGNORED by design),
 per ally player:
   Subject, CharacterID, CharacterSelectionState ("" | "selected" | "locked"), PregamePlayerState,
   CompetitiveTier (CURRENT RANK number, see rank table), IsCaptain,
   PlayerIdentity{ PlayerCardID, PlayerTitleID, AccountLevel, PreferredLevelBorderID,
                   Incognito, HideAccountLevel },
   SeasonalBadgeInfo{ SeasonID, NumberOfWins, WinsByTier (null here), Rank, LeaderboardRank }

-------------------------------------------------------------------------------
PERFORMANCE RULES (target: i3-10110U + Intel UHD running VALORANT at 40-70 fps)
-------------------------------------------------------------------------------
 * One keep-alive HTTP session per host family (no TLS handshake per poll).
 * Adaptive cadence: idle 5s, menu 3s, pre-game 2s, in-game 10s. Backoff on errors, honour 429.
 * Parse ShooterGame.log / read lockfile only on (re)connect, never per poll.
 * Names/parties are fetched once per match (a few retries), MMR once per player per 10 min.
 * Re-render only when the view-model actually changes (timer excluded from change detection).
 * Assets are downloaded once, cached on disk, never fetched at render time.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import re
import time
from concurrent.futures import ThreadPoolExecutor

import requests
import urllib3

# The local Riot Client uses a self-signed certificate. verify=False is used ONLY for 127.0.0.1.
urllib3.disable_warnings(urllib3.exceptions.InsecureRequestWarning)


# =============================================================================
# CONFIG
# =============================================================================
EXTENDED_STATS = False            # RR / peak / win rate per ally (see POLICY 4). CLI: --extended
POLL = {"idle": 5.0, "menu": 3.0, "pregame": 2.0, "ingame": 10.0}   # seconds
BACKOFF_MAX = 15.0
TIMEOUT = (2.0, 4.0)              # (connect, read) seconds
MMR_TTL_SECONDS = 600
NAME_FETCH_ATTEMPTS = 4           # chat rooms can take a moment to populate at match start
CAPTURE_DIR = "captures"

LOCALAPPDATA = os.environ.get("LOCALAPPDATA", "")
LOCKFILE_PATH = os.path.join(LOCALAPPDATA, r"Riot Games\Riot Client\Config\lockfile")
SHOOTER_LOG_PATH = os.path.join(LOCALAPPDATA, r"VALORANT\Saved\Logs\ShooterGame.log")

# Static client-platform header (base64 JSON: PC / Windows / 10.0.19042.1.256.64bit).
CLIENT_PLATFORM = (
    "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9T"
    "VmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIlVua25vd24i"
    "DQp9"
)

# Region -> shard (docs). "pbe" is its own shard on region na.
REGION_TO_SHARD = {"na": "na", "latam": "na", "br": "na", "eu": "eu", "ap": "ap", "kr": "kr"}

# Starting side by TeamID. [UNVERIFIED] This mapping comes from the project spec (Blue=Defense,
# Red=Attack). VERIFY in the first 2-3 live matches against the in-game ATTACKERS/DEFENDERS label.
# If it is wrong, flip it HERE (one place). Non-bomb modes use other TeamIDs -> label "N/A".
SIDE_BY_TEAM = {"Blue": "DEFENSE", "Red": "ATTACK"}

# Internal MapID path -> display name. Unknown maps fall back to the codename segment.
# NOTE: Pearl = "Pitt", Abyss = "Infinity" (an earlier draft mapped Pitt to Abyss: wrong).
MAPS = {
    "/Game/Maps/Ascent/Ascent": "Ascent",
    "/Game/Maps/Bonsai/Bonsai": "Split",
    "/Game/Maps/Canyon/Canyon": "Fracture",
    "/Game/Maps/Duality/Duality": "Bind",
    "/Game/Maps/Foxtrot/Foxtrot": "Breeze",
    "/Game/Maps/Port/Port": "Icebox",
    "/Game/Maps/Triad/Triad": "Haven",
    "/Game/Maps/Pitt/Pitt": "Pearl",
    "/Game/Maps/Jam/Jam": "Lotus",
    "/Game/Maps/Juliett/Juliett": "Sunset",
    "/Game/Maps/Infinity/Infinity": "Abyss",
    "/Game/Maps/Rook/Rook": "Corrode",          # [UNVERIFIED codename]
    "/Game/Maps/Poveglia/Range": "The Range",   # [UNVERIFIED codename]
}

# Agent UUID (lowercase) -> name. Partly from memory: unknown UUIDs show raw. The asset index
# (valorant-api.com, see AssetIndex) is the source of truth at runtime.
AGENTS = {
    "5f8d3a7f-467b-97f3-062c-13acf203c006": "Breach",
    "f94c3b30-42be-e959-889c-5aa313dba261": "Raze",
    "22697a3d-45bf-8dd7-4fec-84a9e28c69d7": "Chamber",
    "601dbbe7-43ce-be57-2a40-4abd24953621": "KAY/O",
    "6f2a04ca-43e0-be17-7f36-b3908627744d": "Skye",
    "117ed9e3-49f3-6512-3ccf-0cada7e3823b": "Cypher",
    "ded3520f-4264-bfed-162d-b080e2abccf9": "Sova",
    "1e58de9c-4950-5125-93e9-a0aee9f98746": "Killjoy",
    "95b78ed7-4637-86d9-7e41-71ba8c293152": "Harbor",
    "707eab51-4836-f488-046a-cda6bf494859": "Viper",
    "eb93336a-449b-9c1b-0a54-a891f7921d69": "Phoenix",
    "41fb69c1-4189-7b37-f117-bcaf1e96f1bf": "Astra",
    "9f0d8ba9-4140-b941-57d3-a7ad57c6b417": "Brimstone",
    "0e38b510-41a8-5780-5e8f-568b2a4f2d6c": "Iso",
    "1dbf2edd-4729-0984-3115-daa5eed44993": "Clove",
    "bb2a4828-46eb-8cd1-e765-15848195d751": "Neon",
    "7f94d92c-4234-0a36-9646-3a87eb8b5c89": "Yoru",
    "569fdd95-4d10-43ab-ca70-79becc718b46": "Sage",
    "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc": "Reyna",
    "8e253930-4c05-31dd-1b6c-968525494517": "Omen",
    "add6443a-41bd-e414-f6ad-e58d267f4e95": "Jett",
    "cc8b64c8-4b25-4ff9-6e7f-37b4da43d235": "Deadlock",
    "e370fa57-4757-3604-3648-499e1f642d3f": "Gekko",
    "dade69b4-4f5a-8528-247b-219e5a1facd6": "Fade",
    "efba5359-4016-a1e5-7626-b1ae76895940": "Vyse",
    "b444168c-4e35-8076-db47-ef9bf368f384": "Tejo",
    "df1cb487-4902-002e-5c17-d28e83e78588": "Waylay",
    "92eeef5d-43b5-1d4a-8d03-b3927a09034b": "Veto",
}

# QueueID -> label [UNVERIFIED ids except competitive/unrated]. "" = custom game.
QUEUES = {
    "competitive": "Competitive", "unrated": "Unrated", "swiftplay": "Swiftplay",
    "spikerush": "Spike Rush", "deathmatch": "Deathmatch", "ggteam": "Escalation",
    "onefa": "Replication", "hurm": "Team Deathmatch", "snowball": "Snowball Fight",
    "premier": "Premier", "": "Custom",
}

# Rank tiers (CompetitiveTier). DOCS/valorant-api: 0 = Unranked (1,2 unused), 3..5 Iron 1-3,
# 6..8 Bronze, 9..11 Silver, 12..14 Gold, 15..17 Platinum, 18..20 Diamond, 21..23 Ascendant,
# 24..26 Immortal, 27 Radiant.
DIVISIONS = ["Iron", "Bronze", "Silver", "Gold", "Platinum", "Diamond", "Ascendant", "Immortal"]

# Rank icon URL pattern seen in valorant-api sample data. The episode UUID changes over time, so
# the real app must resolve the CURRENT set via /v1/competitivetiers (AssetIndex.parse_tiers).
RANK_ICON_URL = "https://media.valorant-api.com/competitivetiers/{episode}/{tier}/{size}.png"
RANK_ICON_FALLBACK_EPISODE = "03621f52-342b-cf4e-4f86-9350a49c6d04"


def rank_name(tier) -> str:
    tier = int(tier or 0)
    if tier == 27:
        return "Radiant"
    if 3 <= tier <= 26:
        return f"{DIVISIONS[(tier - 3) // 3]} {(tier - 3) % 3 + 1}"
    return "Unranked"


def rank_division(tier) -> str:
    tier = int(tier or 0)
    if tier == 27:
        return "Radiant"
    if 3 <= tier <= 26:
        return DIVISIONS[(tier - 3) // 3]
    return "Unranked"


# =============================================================================
# EXCEPTIONS
# =============================================================================
class SetupError(Exception):
    """Riot Client / VALORANT is not ready yet. Message is shown to the user."""


class AuthExpired(Exception):
    """GLZ/PD answered 400/401: tokens or client version are stale."""


class RateLimited(Exception):
    def __init__(self, retry_after: float):
        super().__init__(f"HTTP 429 (retrying in {retry_after:.0f}s)")
        self.retry_after = retry_after


# =============================================================================
# SESSION: lockfile -> tokens -> version/region/shard -> headers
# =============================================================================
RELEASE_RE = re.compile(r"^release-\d+\.\d+")


def normalize_client_version(raw: str) -> str:
    """Make it look like release-XX.XX-shipping-XX-XXXXXXX."""
    raw = raw.strip()
    if "shipping" in raw:
        return raw
    m = re.match(r"^(release-\d+\.\d+)-(.+)$", raw)
    return f"{m.group(1)}-shipping-{m.group(2)}" if m else raw


class Riot:
    def __init__(self):
        # Two keep-alive sessions: local client (self-signed) and Riot servers (valid TLS).
        self.local = requests.Session()
        self.local.verify = False
        self.remote = requests.Session()
        self.reset()

    def reset(self):
        self.port = None
        self.local_headers = None
        self.riot_headers = None
        self.puuid = None
        self.region = None
        self.shard = None
        self.client_version = None

    @property
    def ready(self) -> bool:
        return self.riot_headers is not None

    # ---- lockfile: name:pid:port:password:protocol (plain read, no locking) ----------------
    def _read_lockfile(self):
        try:
            with open(LOCKFILE_PATH, "r", encoding="utf-8") as f:
                raw = f.read().strip()
        except FileNotFoundError:
            raise SetupError("Riot Client is not running (lockfile not found).")
        except OSError as exc:
            raise SetupError(f"Could not read the lockfile ({exc.__class__.__name__}).")
        parts = raw.split(":")
        if len(parts) != 5:
            raise SetupError("Riot Client is still starting (lockfile not ready).")
        return parts[2], parts[3]

    # ---- local API --------------------------------------------------------------------------
    def local_get(self, path: str):
        return self.local.get(
            f"https://127.0.0.1:{self.port}{path}", headers=self.local_headers, timeout=TIMEOUT
        )

    def _fetch_entitlements(self):
        try:
            resp = self.local_get("/entitlements/v1/token")
        except requests.exceptions.RequestException:
            raise SetupError("Riot Client local API is not reachable yet.")
        if resp.status_code != 200:
            raise SetupError(f"Waiting for Riot login (entitlements HTTP {resp.status_code}).")
        try:
            d = resp.json()
            return d["accessToken"], d["token"], d["subject"]
        except (ValueError, KeyError):
            raise SetupError("Riot Client returned an unexpected token response.")

    # ---- version / region / shard: log first, then fallbacks --------------------------------
    @staticmethod
    def _from_log() -> dict:
        try:
            with open(SHOOTER_LOG_PATH, "r", encoding="utf-8", errors="ignore") as f:
                text = f.read()
        except OSError:
            return {}
        out = {}
        versions = re.findall(r"CI server version:\s*(\S+)", text)
        if versions:
            out["version"] = normalize_client_version(versions[-1])
        m = re.search(r"https://glz-(.+?)-1\.(.+?)\.a\.pvp\.net", text)
        if m:
            out["region"], out["shard"] = m.group(1), m.group(2)
        return out

    def _from_sessions(self) -> dict:
        """[UNVERIFIED shape] /product-session/v1/external-sessions -> version + launch args."""
        out = {}
        try:
            r = self.local_get("/product-session/v1/external-sessions")
            if r.status_code != 200:
                return out
            for s in (r.json() or {}).values():
                if not isinstance(s, dict) or s.get("productId") != "valorant":
                    continue
                v = s.get("version") or ""
                if RELEASE_RE.match(v):
                    out["version"] = normalize_client_version(v)
                for arg in (s.get("launchConfiguration") or {}).get("arguments", []):
                    m = re.match(r"-ares-deployment=(\w+)", arg)
                    if m:
                        out["region"] = m.group(1)
                break
        except (requests.exceptions.RequestException, ValueError, AttributeError):
            pass
        return out

    def _version_from_valorant_api(self):
        """[UNVERIFIED field name] third-party version endpoint, last resort."""
        try:
            r = self.remote.get("https://valorant-api.com/v1/version", timeout=TIMEOUT)
            v = (r.json().get("data") or {}).get("riotClientVersion") or ""
            return normalize_client_version(v) if RELEASE_RE.match(v) else None
        except (requests.exceptions.RequestException, ValueError, AttributeError):
            return None

    def refresh(self):
        """(Re)read lockfile, fetch tokens, resolve version/region/shard, rebuild headers.
        Called at start and automatically on 400/401 from GLZ/PD."""
        port, password = self._read_lockfile()
        self.port = port
        basic = base64.b64encode(f"riot:{password}".encode()).decode()
        self.local_headers = {"Authorization": f"Basic {basic}"}

        access_token, ent_token, self.puuid = self._fetch_entitlements()

        info = self._from_log()
        if not (info.get("version") and info.get("region")):
            fallback = self._from_sessions()
            for k, v in fallback.items():
                info.setdefault(k, v)
        if not info.get("version"):
            info["version"] = self._version_from_valorant_api()
        if info.get("region") and not info.get("shard"):
            info["shard"] = REGION_TO_SHARD.get(info["region"])
        if not (info.get("version") and info.get("region") and info.get("shard")):
            raise SetupError("VALORANT is starting (version / region not available yet).")

        self.client_version = info["version"]
        self.region, self.shard = info["region"], info["shard"]
        self.riot_headers = {
            "Authorization": f"Bearer {access_token}",
            "X-Riot-Entitlements-JWT": ent_token,
            "X-Riot-ClientVersion": self.client_version,
            "X-Riot-ClientPlatform": CLIENT_PLATFORM,
        }

    # ---- GET-only helpers for Riot servers --------------------------------------------------
    def _check(self, resp, path):
        if resp.status_code in (400, 401):
            raise AuthExpired(f"HTTP {resp.status_code} on {path}")
        if resp.status_code == 429:
            try:
                wait = float(resp.headers.get("Retry-After", 5))
            except ValueError:
                wait = 5.0
            raise RateLimited(wait)
        return resp

    def glz_get(self, path: str):
        url = f"https://glz-{self.region}-1.{self.shard}.a.pvp.net{path}"
        return self._check(self.remote.get(url, headers=self.riot_headers, timeout=TIMEOUT), path)

    def pd_get(self, path: str):
        url = f"https://pd.{self.shard}.a.pvp.net{path}"
        return self._check(self.remote.get(url, headers=self.riot_headers, timeout=TIMEOUT), path)


# =============================================================================
# POLLING
# =============================================================================
def poll_game_state(riot: Riot) -> dict:
    """PREGAME (with raw match) | INGAME | MENU | ERROR. 404 on pre-game AND core-game = menu/queue."""
    pre = riot.glz_get(f"/pregame/v1/players/{riot.puuid}")
    if pre.status_code == 200:
        match_id = (pre.json() or {}).get("MatchID")
        if match_id:
            m = riot.glz_get(f"/pregame/v1/matches/{match_id}")
            if m.status_code == 200:
                return {"state": "PREGAME", "match": m.json()}
            if m.status_code != 404:
                return {"state": "ERROR", "detail": f"pre-game match HTTP {m.status_code}"}
        return {"state": "MENU"}
    if pre.status_code == 404:
        core = riot.glz_get(f"/core-game/v1/players/{riot.puuid}")
        if core.status_code == 200:
            return {"state": "INGAME"}
        if core.status_code == 404:
            return {"state": "MENU"}
        return {"state": "ERROR", "detail": f"core-game HTTP {core.status_code}"}
    return {"state": "ERROR", "detail": f"pre-game HTTP {pre.status_code}"}


def poll_with_refresh(riot: Riot) -> dict:
    """Poll; on 400/401 re-read lockfile + tokens (+version) and retry once."""
    try:
        return poll_game_state(riot)
    except AuthExpired:
        riot.refresh()
        return poll_game_state(riot)


# =============================================================================
# PURE PARSERS (unit-testable, no network)
# =============================================================================
def parse_participants(js: dict) -> dict:
    """/chat/v5/participants -> {puuid: (game_name, game_tag)} (only entries with a name)."""
    out = {}
    for p in (js or {}).get("participants", []) or []:
        if p.get("puuid") and p.get("game_name"):
            out[p["puuid"]] = (p["game_name"], p.get("game_tag") or "")
    return out


def parse_presences(js: dict) -> tuple[dict, dict]:
    """/chat/v4/presences -> (names, parties). `private` is base64 JSON; the party id lives in
    `partyId` (older) or `partyPresenceData.partyId` (newer). Both are handled."""
    names, parties = {}, {}
    for p in (js or {}).get("presences", []) or []:
        puuid = p.get("puuid")
        if p.get("product") != "valorant" or not puuid:
            continue
        if p.get("game_name"):
            names[puuid] = (p["game_name"], p.get("game_tag") or "")
        private = p.get("private")
        if private:
            try:
                data = json.loads(base64.b64decode(private + "=" * (-len(private) % 4)))
                pid = data.get("partyId") or (data.get("partyPresenceData") or {}).get("partyId")
                if pid:
                    parties[puuid] = pid
            except (ValueError, TypeError):
                pass
    return names, parties


def summarize_mmr(mmr: dict, season_id: str | None) -> dict | None:
    """/mmr/v1/players/{puuid} -> {rr, peak_tier, peak_name, games, wins, win_rate, leaderboard}.
    Peak = highest tier seen in any season's WinsByTier / final CompetitiveTier (an approximation).
    Returns None if the player hides their act rank badge (POLICY 3)."""
    if not mmr or mmr.get("IsActRankBadgeHidden"):
        return None
    comp = (mmr.get("QueueSkills") or {}).get("competitive") or {}
    seasons = comp.get("SeasonalInfoBySeasonID") or {}
    peak = 0
    for s in seasons.values():
        tiers = [int(k) for k in (s.get("WinsByTier") or {}) if str(k).isdigit()]
        peak = max([peak, s.get("CompetitiveTier") or 0] + tiers)
    cur = seasons.get(season_id) or {}
    games, wins = cur.get("NumberOfGames"), cur.get("NumberOfWins")
    return {
        "rr": cur.get("RankedRating"),
        "peak_tier": peak,
        "peak_name": rank_name(peak),
        "games": games,
        "wins": wins,
        "win_rate": round(100.0 * wins / games) if games else None,
        "leaderboard": cur.get("LeaderboardRank") or None,
    }


def parse_game_pod(pod: str | None) -> str | None:
    """[UNVERIFIED format] e.g. 'aresriot.aws-rclusterprod-mum1-1.ap-gp-mumbai-1' -> 'mumbai'."""
    m = re.search(r"-gp-([a-z0-9]+)-\d+$", pod or "")
    return m.group(1) if m else None


def current_season_id(players: list) -> str | None:
    """Most common non-empty SeasonalBadgeInfo.SeasonID among the allies = the act being shown."""
    counts: dict = {}
    for p in players:
        sid = (p.get("SeasonalBadgeInfo") or {}).get("SeasonID")
        if sid:
            counts[sid] = counts.get(sid, 0) + 1
    return max(counts, key=counts.get) if counts else None


def resolve_map(map_id) -> str:
    if not map_id:
        return "Unknown"
    return MAPS.get(map_id, map_id.rstrip("/").split("/")[-1])


def resolve_queue(queue_id) -> str:
    queue_id = queue_id or ""
    return QUEUES.get(queue_id, queue_id.title())


# =============================================================================
# VIEW MODEL (the contract the UI consumes)
# =============================================================================
def build_view_model(match: dict, my_puuid: str, names=None, parties=None, extended=None) -> dict:
    """Pure function: raw pre-game match (+ optional names/parties/extended) -> UI JSON.
    Only AllyTeam is read. EnemyTeam is deliberately ignored (POLICY 2)."""
    names, parties, extended = names or {}, parties or {}, extended or {}
    ally = match.get("AllyTeam") or {}
    team_id = ally.get("TeamID")
    players = ally.get("Players") or []

    # Premade stacks: 2+ allies sharing a party id (labels A, B, ...).
    by_party: dict = {}
    for p in players:
        pid = parties.get(p.get("Subject"))
        if pid:
            by_party.setdefault(pid, []).append(p.get("Subject"))
    letters: dict = {}
    for pid, members in by_party.items():
        if len(members) >= 2:
            letters[pid] = chr(ord("A") + len(letters))

    allies, locked, ranked_tiers = [], 0, []
    for p in players:
        subj = p.get("Subject", "")
        ident = p.get("PlayerIdentity") or {}
        badge = p.get("SeasonalBadgeInfo") or {}
        is_me = subj == my_puuid

        hidden_name = bool(ident.get("Incognito")) and not is_me           # POLICY 3
        hidden_level = bool(ident.get("HideAccountLevel")) and not is_me   # POLICY 3
        nm = None if hidden_name else names.get(subj)

        sel = p.get("CharacterSelectionState")
        lock_state = "locked" if sel == "locked" else ("selecting" if sel == "selected" else "none")
        locked += lock_state == "locked"

        tier = int(p.get("CompetitiveTier") or 0)
        if tier >= 3:
            ranked_tiers.append(tier)

        char_id = (p.get("CharacterID") or "").lower()
        allies.append({
            "puuid": subj,
            "is_me": is_me,
            "is_captain": bool(p.get("IsCaptain")),
            "name": nm[0] if nm else None,
            "tag": nm[1] if nm else None,
            "name_hidden": hidden_name,
            "level": None if hidden_level else ident.get("AccountLevel"),
            "agent": {"id": char_id or None, "name": AGENTS.get(char_id) if char_id else None},
            "lock_state": lock_state,
            "rank": {
                "tier": tier,
                "name": rank_name(tier),
                "division": rank_division(tier),
                "ranked": tier >= 3,
                "leaderboard": badge.get("LeaderboardRank") or None,
            },
            "party": letters.get(parties.get(subj)),
            "extended": extended.get(subj),
        })

    avg = sum(ranked_tiers) / len(ranked_tiers) if ranked_tiers else None
    ns = match.get("PhaseTimeRemainingNS")
    pod = match.get("GamePodID")
    return {
        "state": "PREGAME",
        "match_id": match.get("ID"),
        "map": {"id": match.get("MapID"), "name": resolve_map(match.get("MapID"))},
        "queue": {
            "id": match.get("QueueID") or "",
            "name": resolve_queue(match.get("QueueID")),
            "is_ranked": bool(match.get("IsRanked")),
        },
        "side": {"team_id": team_id, "label": SIDE_BY_TEAM.get(team_id, "N/A")},
        "phase": {
            "state": match.get("PregameState"),
            "seconds_left": round(ns / 1e9, 1) if isinstance(ns, (int, float)) else None,
        },
        "server": {"pod_id": pod, "city": parse_game_pod(pod)},
        "allies": allies,
        "summary": {
            "locked": locked,
            "total": len(players),
            "ranked_count": len(ranked_tiers),
            "avg_tier": round(avg, 2) if avg is not None else None,
            "avg_rank": rank_name(round(avg)) if avg is not None else None,
            "stacks": [
                {"letter": letters[pid], "members": members}
                for pid, members in by_party.items() if pid in letters
            ],
        },
    }


# =============================================================================
# PER-MATCH CONTEXT: names / parties / extended stats (fetched sparingly)
# =============================================================================
class MatchContext:
    def __init__(self, match_id):
        self.match_id = match_id
        self.names: dict = {}
        self.parties: dict = {}
        self.attempts = 0
        self.mmr_cache: dict = {}     # puuid -> (timestamp, summary|None)

    def needs_identity_fetch(self, players) -> bool:
        if self.attempts >= NAME_FETCH_ATTEMPTS:
            return False
        for p in players:
            ident = p.get("PlayerIdentity") or {}
            if ident.get("Incognito"):
                continue                      # we do not look up hidden players
            if p.get("Subject") not in self.names:
                return True
        return not self.parties

    def fetch_identity(self, riot: Riot, save=None):
        """Local GETs only: chat participants (names) + presences (names + party ids)."""
        self.attempts += 1
        try:
            r = riot.local_get("/chat/v5/participants")
            if r.status_code == 200:
                js = r.json()
                if save:
                    save("participants", js)
                self.names.update(parse_participants(js))
            r = riot.local_get("/chat/v4/presences")
            if r.status_code == 200:
                js = r.json()
                if save:
                    save("presences", js)
                n, parties = parse_presences(js)
                for k, v in n.items():
                    self.names.setdefault(k, v)
                self.parties.update(parties)
        except (requests.exceptions.RequestException, ValueError):
            pass

    def fetch_extended(self, riot: Riot, puuids, season_id, save=None) -> dict:
        now = time.time()
        todo = [p for p in puuids if p not in self.mmr_cache or now - self.mmr_cache[p][0] > MMR_TTL_SECONDS]

        def one(p):
            try:
                r = riot.pd_get(f"/mmr/v1/players/{p}")
                if r.status_code == 200:
                    js = r.json()
                    if save:
                        save(f"mmr_{p[:8]}", js)
                    return summarize_mmr(js, season_id)
            except requests.exceptions.RequestException:
                pass
            return None

        if todo:
            # AuthExpired / RateLimited propagate to the main loop on purpose.
            with ThreadPoolExecutor(max_workers=min(5, len(todo))) as pool:
                for p, res in zip(todo, pool.map(one, todo)):
                    self.mmr_cache[p] = (now, res)
        return {p: self.mmr_cache[p][1] for p in puuids if self.mmr_cache.get(p, (0, None))[1]}


# =============================================================================
# CAPTURE (redacted raw payloads so the real schema can be checked / used as fixtures)
# =============================================================================
SENSITIVE_KEYS = {"TeamMatchToken", "privateJwt", "accessToken", "token", "VoiceSessionID", "MUCName"}


def redact(obj):
    if isinstance(obj, dict):
        return {k: ("<redacted>" if k in SENSITIVE_KEYS else redact(v)) for k, v in obj.items()}
    if isinstance(obj, list):
        return [redact(v) for v in obj]
    return obj


def make_saver(match_id: str):
    os.makedirs(CAPTURE_DIR, exist_ok=True)

    def save(name: str, obj):
        path = os.path.join(CAPTURE_DIR, f"{match_id[:8]}_{name}.json")
        with open(path, "w", encoding="utf-8") as f:
            json.dump(redact(obj), f, indent=2, ensure_ascii=False)
    return save


# =============================================================================
# ASSET INDEX (valorant-api.com): names + image URLs. Download ONCE, cache on disk in the app.
# Response shapes are RECALLED, not verified: run --assets once and compare.
# =============================================================================
class AssetIndex:
    BASE = "https://valorant-api.com/v1"

    @staticmethod
    def parse_agents(js: dict) -> dict:
        return {
            a["uuid"].lower(): {
                "name": a.get("displayName"),
                "icon": a.get("displayIcon"),
                "icon_small": a.get("displayIconSmall"),
                "role": (a.get("role") or {}).get("displayName"),
            }
            for a in (js or {}).get("data", []) if a.get("uuid")
        }

    @staticmethod
    def parse_maps(js: dict) -> dict:
        return {
            m["mapUrl"]: {"name": m.get("displayName"), "splash": m.get("splash"),
                          "list_icon": m.get("listViewIcon")}
            for m in (js or {}).get("data", []) if m.get("mapUrl")
        }

    @staticmethod
    def parse_tiers(js: dict) -> dict:
        """Pick the newest tier set (the one that has tier 27 with an icon), return {tier: info}."""
        for episode in reversed((js or {}).get("data", []) or []):
            tiers = {t.get("tier"): t for t in episode.get("tiers", []) or []}
            if tiers.get(27) and tiers[27].get("smallIcon"):
                return {
                    tier: {"name": (t.get("tierName") or "").title(),
                           "icon_small": t.get("smallIcon"), "icon_large": t.get("largeIcon"),
                           "color": t.get("color")}
                    for tier, t in tiers.items() if t.get("smallIcon")
                }
        return {}

    @classmethod
    def download(cls) -> dict:
        out = {}
        for key, path, parser, params in (
            ("agents", "/agents", cls.parse_agents, {"isPlayableCharacter": "true"}),
            ("maps", "/maps", cls.parse_maps, None),
            ("tiers", "/competitivetiers", cls.parse_tiers, None),
        ):
            r = requests.get(cls.BASE + path, params=params, timeout=15)
            r.raise_for_status()
            out[key] = parser(r.json())
        return out


# =============================================================================
# OUTPUT
# =============================================================================
RULE, THIN = "=" * 70, "-" * 70


def box(title: str, lines: list) -> str:
    return "\n".join([RULE, f"  {title}", RULE, *lines, RULE])


def render_console(view: dict) -> str:
    st = view["state"]
    if st != "PREGAME":
        text = {
            "MENU": "In main menu / queue. Agent Select appears here automatically.",
            "INGAME": "In active match.",
        }.get(st, view.get("detail") or st)
        return box("VALORANT Agent Select Companion", [f"  {text}", THIN,
                                                      "  read-only | Ctrl+C to quit"])
    s = view["summary"]
    has_ext = any(a["extended"] for a in view["allies"])
    lines = [
        f"  Map    : {view['map']['name']}",
        f"  Queue  : {view['queue']['name']}",
        f"  Side   : {view['side']['label']} (starting side; swaps at halftime)",
        f"  Server : {view['server']['city'] or view['server']['pod_id'] or '?'}",
        THIN,
        f"  ALLIES  {s['locked']}/{s['total']} locked | avg rank: {s['avg_rank'] or 'n/a'}",
        THIN,
    ]
    for i, a in enumerate(view["allies"], 1):
        if a["name_hidden"]:
            name = "(hidden)"
        elif a["name"]:
            name = f"{a['name']}#{a['tag']}"
        else:
            name = f"Player {a['puuid'][:6]}"
        if a["is_me"]:
            name += " (you)"
        agent = a["agent"]["name"] or a["agent"]["id"] or "-"
        lvl = f"lv{a['level']}" if a["level"] is not None else "lv?"
        row = (f"  {i}. {name:<26} {agent:<10} {a['lock_state']:<9} "
               f"{a['rank']['name']:<12} {lvl:<6} {('[Stack ' + a['party'] + ']') if a['party'] else ''}")
        lines.append(row)
        if has_ext and a["extended"]:
            e = a["extended"]
            wr = f"{e['win_rate']}%" if e["win_rate"] is not None else "?"
            lines.append(f"       RR {e['rr']}  peak {e['peak_name']}  WR {wr} ({e['games']} games)")
    lines.append(THIN)
    lines.append("  Stacks: " + (", ".join(f"{k['letter']}({len(k['members'])})" for k in s["stacks"])
                                 or "none detected / party data unavailable"))
    return box("VALORANT  -  AGENT SELECT", lines)


def change_key(view: dict) -> str:
    v = dict(view)
    ph = dict(v.get("phase") or {})
    ph.pop("seconds_left", None)          # the timer must not trigger a redraw
    if ph:
        v["phase"] = ph
    return json.dumps(v, sort_keys=True)


def clear_console():
    os.system("cls" if os.name == "nt" else "clear")


# =============================================================================
# MAIN LOOP
# =============================================================================
def run(args) -> int:
    if not LOCALAPPDATA:
        print("LOCALAPPDATA is not set - this is meant for Windows with the Riot Client installed.")
        return 1
    riot, ctx, last_key, backoff = Riot(), None, None, 0.0
    extended_on = EXTENDED_STATS or args.extended
    try:
        while True:
            delay = POLL["idle"]
            try:
                if not riot.ready:
                    riot.refresh()
                snap = poll_with_refresh(riot)
                backoff = 0.0
                st = snap["state"]
                if st == "PREGAME":
                    match = snap["match"]
                    mid = match.get("ID") or ""
                    if ctx is None or ctx.match_id != mid:
                        ctx = MatchContext(mid)
                        if args.capture:
                            make_saver(mid)("pregame_match", match)
                    save = make_saver(mid) if args.capture else None
                    players = (match.get("AllyTeam") or {}).get("Players") or []
                    if ctx.needs_identity_fetch(players):
                        ctx.fetch_identity(riot, save)
                    ext = None
                    if extended_on:
                        ext = ctx.fetch_extended(
                            riot, [p.get("Subject") for p in players],
                            current_season_id(players), save)
                    view = build_view_model(match, riot.puuid, ctx.names, ctx.parties, ext)
                    delay = POLL["pregame"]
                elif st == "INGAME":
                    view, delay = {"state": "INGAME"}, POLL["ingame"]
                    ctx = None
                elif st == "MENU":
                    view, delay = {"state": "MENU"}, POLL["menu"]
                    ctx = None
                else:
                    view, delay = {"state": "ERROR", "detail": snap.get("detail", "")}, POLL["menu"]
            except SetupError as exc:
                riot.reset()
                view = {"state": "WAITING", "detail": f"Waiting for Riot Client / VALORANT... {exc}"}
            except RateLimited as exc:
                view, delay = {"state": "WAITING", "detail": str(exc)}, max(exc.retry_after, POLL["menu"])
            except (AuthExpired, requests.exceptions.RequestException) as exc:
                riot.reset()
                backoff = min(max(1.0, backoff * 2), BACKOFF_MAX)
                delay = backoff
                view = {"state": "WAITING", "detail": f"Reconnecting ({exc.__class__.__name__})..."}

            key = change_key(view)
            if key != last_key:
                last_key = key
                if args.json:
                    print(json.dumps(view, ensure_ascii=False), flush=True)
                else:
                    clear_console()
                    print(render_console(view))
            if args.once:
                return 0
            time.sleep(delay)
    except KeyboardInterrupt:
        print("\nStopped.")
        return 0


# =============================================================================
# SELF-TEST (offline). Also the golden-test oracle for the port.
# =============================================================================
def _fixture_match() -> dict:
    def pl(subj, agent, state, tier, incog=False, hide_lvl=False, lb=0, captain=False):
        return {
            "Subject": subj, "CharacterID": agent, "CharacterSelectionState": state,
            "PregamePlayerState": "joined", "CompetitiveTier": tier, "IsCaptain": captain,
            "PlayerIdentity": {"Subject": subj, "AccountLevel": 120, "Incognito": incog,
                               "HideAccountLevel": hide_lvl},
            "SeasonalBadgeInfo": {"SeasonID": "season-5" if tier else "", "NumberOfWins": 10,
                                  "WinsByTier": None, "Rank": tier, "LeaderboardRank": lb},
        }
    return {
        "ID": "11111111-2222-3333-4444-555555555555", "MapID": "/Game/Maps/Pitt/Pitt",
        "QueueID": "competitive", "IsRanked": True, "PregameState": "character_select_active",
        "GamePodID": "aresriot.aws-rclusterprod-mum1-1.ap-gp-mumbai-1",
        "PhaseTimeRemainingNS": 42_500_000_000, "EnemyTeam": {"TeamID": "Blue", "Players": [
            {"Subject": "ENEMY-MUST-BE-IGNORED"}]},
        "AllyTeam": {"TeamID": "Red", "Players": [
            pl("me", "ADD6443A-41BD-E414-F6AD-E58D267F4E95", "locked", 14, captain=True),
            pl("p2", "ded3520f-4264-bfed-162d-b080e2abccf9", "selected", 17),
            pl("p3", "", "", 0),
            pl("p4", "8e253930-4c05-31dd-1b6c-968525494517", "locked", 21, incog=True, hide_lvl=True),
            pl("p5", "unknown-agent-uuid", "locked", 27, lb=312),
        ]},
    }


def selftest() -> int:
    ok = True

    def check(label, cond):
        nonlocal ok
        print(("PASS  " if cond else "FAIL  ") + label)
        ok &= bool(cond)

    # ranks
    check("rank 3 = Iron 1", rank_name(3) == "Iron 1")
    check("rank 26 = Immortal 3", rank_name(26) == "Immortal 3")
    check("rank 27 = Radiant", rank_name(27) == "Radiant")
    check("rank 0/1/2 = Unranked", all(rank_name(t) == "Unranked" for t in (0, 1, 2)))
    check("rank 14 = Gold 3", rank_name(14) == "Gold 3")
    # version
    check("version gets -shipping", normalize_client_version("release-09.08-12-2849102")
          == "release-09.08-shipping-12-2849102")
    check("version unchanged if already ok", normalize_client_version("release-09.08-shipping-12-2849102")
          == "release-09.08-shipping-12-2849102")
    # pod / maps / queue
    check("game pod city", parse_game_pod("aresriot.aws-rclusterprod-mum1-1.ap-gp-mumbai-1") == "mumbai")
    check("Pitt = Pearl, Infinity = Abyss", resolve_map("/Game/Maps/Pitt/Pitt") == "Pearl"
          and resolve_map("/Game/Maps/Infinity/Infinity") == "Abyss")
    check("unknown map falls back to codename", resolve_map("/Game/Maps/Foo/Foo") == "Foo")
    check("custom queue label", resolve_queue("") == "Custom")

    # presences / participants
    priv_new = base64.b64encode(json.dumps({"partyPresenceData": {"partyId": "P1"}}).encode()).decode().rstrip("=")
    priv_old = base64.b64encode(json.dumps({"partyId": "P1"}).encode()).decode()
    names, parties = parse_presences({"presences": [
        {"product": "valorant", "puuid": "me", "game_name": "Naman", "game_tag": "IND", "private": priv_new},
        {"product": "valorant", "puuid": "p2", "game_name": "Friend", "game_tag": "01", "private": priv_old},
        {"product": "league_of_legends", "puuid": "x", "game_name": "no", "game_tag": "no"},
    ]})
    check("presence parties (new + old format)", parties == {"me": "P1", "p2": "P1"})
    check("presence ignores other products", "x" not in names)
    check("participants parser", parse_participants({"participants": [
        {"puuid": "p3", "game_name": "Rando", "game_tag": "02"}, {"puuid": "p9", "game_name": ""}]})
        == {"p3": ("Rando", "02")})

    # extended stats
    mmr = {"IsActRankBadgeHidden": False, "QueueSkills": {"competitive": {"SeasonalInfoBySeasonID": {
        "season-5": {"CompetitiveTier": 14, "RankedRating": 45, "NumberOfGames": 20, "NumberOfWins": 11,
                     "WinsByTier": {"13": 4, "14": 7}, "LeaderboardRank": 0},
        "season-4": {"CompetitiveTier": 12, "WinsByTier": {"12": 3, "15": 5}},
    }}}}
    ext = summarize_mmr(mmr, "season-5")
    check("extended: RR/peak/winrate", ext["rr"] == 45 and ext["peak_tier"] == 15
          and ext["peak_name"] == "Platinum 1" and ext["win_rate"] == 55)
    check("extended: hidden badge -> None", summarize_mmr({"IsActRankBadgeHidden": True}, "season-5") is None)

    # view model
    match = _fixture_match()
    check("season id detection", current_season_id(match["AllyTeam"]["Players"]) == "season-5")
    view = build_view_model(match, "me",
                            names={"me": ("Naman", "IND"), "p2": ("Friend", "01"), "p4": ("Sneaky", "99")},
                            parties={"me": "P1", "p2": "P1", "p3": "P2"},
                            extended={"p2": ext})
    a = {x["puuid"]: x for x in view["allies"]}
    check("side Red = ATTACK", view["side"]["label"] == "ATTACK")
    check("map Pearl / queue Competitive", view["map"]["name"] == "Pearl" and view["queue"]["name"] == "Competitive")
    check("timer seconds", view["phase"]["seconds_left"] == 42.5)
    check("server city", view["server"]["city"] == "mumbai")
    check("5 allies, enemy ignored", len(view["allies"]) == 5 and "ENEMY-MUST-BE-IGNORED" not in json.dumps(view))
    check("agent uuid lowercased + named", a["me"]["agent"]["name"] == "Jett")
    check("unknown agent keeps raw id", a["p5"]["agent"]["id"] == "unknown-agent-uuid" and a["p5"]["agent"]["name"] is None)
    check("lock states", (a["me"]["lock_state"], a["p2"]["lock_state"], a["p3"]["lock_state"])
          == ("locked", "selecting", "none"))
    check("ranks mapped", (a["me"]["rank"]["name"], a["p5"]["rank"]["name"], a["p3"]["rank"]["ranked"])
          == ("Gold 3", "Radiant", False))
    check("Incognito name hidden, level hidden", a["p4"]["name"] is None and a["p4"]["name_hidden"]
          and a["p4"]["level"] is None)
    check("own name shown", a["me"]["name"] == "Naman" and a["me"]["is_me"])
    check("stack A = me + p2 only", a["me"]["party"] == "A" and a["p2"]["party"] == "A"
          and a["p3"]["party"] is None and len(view["summary"]["stacks"]) == 1)
    check("avg rank over ranked allies", view["summary"]["ranked_count"] == 4
          and view["summary"]["avg_tier"] == 19.75 and view["summary"]["avg_rank"] == "Diamond 3")
    check("leaderboard rank kept", a["p5"]["rank"]["leaderboard"] == 312)
    check("extended attached to p2 only", a["p2"]["extended"]["peak_name"] == "Platinum 1" and a["me"]["extended"] is None)
    check("deathmatch-style TeamID -> N/A", build_view_model(
        {"AllyTeam": {"TeamID": "some-uuid", "Players": []}}, "me")["side"]["label"] == "N/A")
    k1 = change_key(view)
    v2 = json.loads(json.dumps(view))
    v2["phase"]["seconds_left"] = 10.0
    check("timer change does not change redraw key", change_key(v2) == k1)
    check("console renders", "AGENT SELECT" in render_console(view) and "Stack A" in render_console(view))
    check("redaction", redact({"TeamMatchToken": "x", "a": [{"privateJwt": "y", "ok": 1}]})
          == {"TeamMatchToken": "<redacted>", "a": [{"privateJwt": "<redacted>", "ok": 1}]})

    # asset index parsers (shapes recalled - see AssetIndex docstring)
    tiers = AssetIndex.parse_tiers({"data": [
        {"tiers": [{"tier": 27, "tierName": "RADIANT", "smallIcon": "old"}]},
        {"tiers": [{"tier": 3, "tierName": "IRON 1", "smallIcon": "i1"},
                   {"tier": 27, "tierName": "RADIANT", "smallIcon": "r27", "largeIcon": "R27"},
                   {"tier": 1, "tierName": "Unused1", "smallIcon": None}]}]})
    check("asset tiers: newest set, skips icon-less", tiers[27]["icon_small"] == "r27" and 1 not in tiers
          and tiers[3]["name"] == "Iron 1")
    check("asset agents", AssetIndex.parse_agents({"data": [{"uuid": "ABC", "displayName": "X",
          "displayIcon": "i", "displayIconSmall": "s", "role": {"displayName": "Duelist"}}]})
          ["abc"]["role"] == "Duelist")

    print("\nALL TESTS PASSED" if ok else "\nSOME TESTS FAILED")
    return 0 if ok else 1


# =============================================================================
# ENTRY POINT
# =============================================================================
def main() -> int:
    ap = argparse.ArgumentParser(description="VALORANT Agent Select companion (read-only reference).")
    ap.add_argument("--selftest", action="store_true", help="run offline tests and exit")
    ap.add_argument("--json", action="store_true", help="print one JSON view-model per change")
    ap.add_argument("--capture", action="store_true", help=f"save redacted raw payloads to ./{CAPTURE_DIR}")
    ap.add_argument("--extended", action="store_true", help="RR / peak / win rate per ally (see POLICY 4)")
    ap.add_argument("--once", action="store_true", help="poll once and exit")
    ap.add_argument("--assets", action="store_true", help="download and summarise the valorant-api.com asset index")
    args = ap.parse_args()

    if args.selftest:
        return selftest()
    if args.assets:
        idx = AssetIndex.download()
        print({k: len(v) for k, v in idx.items()})
        print("sample agent:", next(iter(idx["agents"].items()), None))
        print("tier 27:", idx["tiers"].get(27))
        return 0
    return run(args)


if __name__ == "__main__":
    raise SystemExit(main())


# =============================================================================
# EXTENSION POINTS (all GET-only; keep them inside poll_with_refresh so 400/401 auto-refresh works)
# =============================================================================
#  * Pre-game loadouts (ally skins): riot.glz_get(f"/pregame/v1/matches/{match_id}/loadouts")   [DOCS: exists]
#  * Your party / queue state:       riot.glz_get(f"/parties/v1/players/{riot.puuid}") then
#                                    riot.glz_get(f"/parties/v1/parties/{party_id}")            [DOCS: listed]
#  * Your own RR history / match recap (post-game review, not during play):
#        riot.pd_get(f"/mmr/v1/players/{riot.puuid}/competitiveupdates")                        [DOCS: listed]
#        riot.pd_get(f"/match-history/v1/history/{riot.puuid}"), /match-details/v1/matches/{id} [DOCS: listed]