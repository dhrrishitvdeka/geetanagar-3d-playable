use geet_world::QualityPreset;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const DAY_START: f32 = 6.5;
pub const DAY_END: f32 = 18.0;
/// 1 game hour = 2 real minutes (0.5 game minutes per real second).
pub const MINUTES_PER_SECOND: f32 = 0.5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestStatus {
    Active,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestProgress {
    pub status: QuestStatus,
    pub step: usize,
    pub updated_seq: u64,
    #[serde(default)]
    pub counter: u32,
    #[serde(default)]
    pub timer: f32,
    #[serde(default)]
    pub flag: bool,
    #[serde(default)]
    pub spot: Option<[f32; 2]>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub job_id: Option<u64>,
}

impl Default for QuestProgress {
    fn default() -> Self {
        Self {
            status: QuestStatus::Active,
            step: 0,
            updated_seq: 0,
            counter: 0,
            timer: 0.0,
            flag: false,
            spot: None,
            tags: Vec::new(),
            job_id: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FriendRecord {
    pub points: i32,
    pub last_talk_day: u32,
    pub last_gift_day: u32,
    pub last_perk_day: u32,
    pub name: String,
    pub title: String,
    pub knows_likes: bool,
}

impl FriendRecord {
    pub fn new(name: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            points: 0,
            last_talk_day: 0,
            last_gift_day: 0,
            last_perk_day: 0,
            name: name.into(),
            title: title.into(),
            knows_likes: false,
        }
    }

    pub fn level(&self) -> u8 {
        if self.points >= 36 {
            3
        } else if self.points >= 18 {
            2
        } else if self.points >= 6 {
            1
        } else {
            0
        }
    }

    pub fn level_label(&self) -> &'static str {
        match self.level() {
            3 => "Close friend",
            2 => "Friend",
            1 => "Acquaintance",
            _ => "Stranger",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameStats {
    pub distance: f32,
    pub goals: u32,
    pub deliveries: u32,
    pub photos: u32,
    pub talks: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameState {
    pub schema_version: u32,
    pub money: i32,
    pub inv: FxHashMap<String, u32>,
    pub quests: FxHashMap<String, QuestProgress>,
    pub flags: FxHashMap<String, bool>,
    pub collected: Vec<String>,
    pub discovered: Vec<String>,
    pub friends: FxHashMap<String, FriendRecord>,
    pub stats: GameStats,
    pub time: f32,
    pub day: u32,
    pub player_pos: [f32; 3],
    pub wear: Option<String>,
    pub look_seed: u32,
    #[serde(skip)]
    pub buffs: FxHashMap<String, f32>,
    #[serde(skip)]
    pub day_ended: bool,
}

impl Default for GameState {
    fn default() -> Self {
        Self::new_with_look(2026)
    }
}

impl GameState {
    pub fn new_with_look(look_seed: u32) -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            money: 50,
            inv: FxHashMap::default(),
            quests: FxHashMap::default(),
            flags: FxHashMap::default(),
            collected: Vec::new(),
            discovered: Vec::new(),
            friends: FxHashMap::default(),
            stats: GameStats::default(),
            time: 7.0,
            day: 1,
            player_pos: [-24.5, -39.0, 0.0],
            wear: None,
            look_seed,
            buffs: FxHashMap::default(),
            day_ended: false,
        }
    }

    /// Full reset while preserving the player's chosen appearance seed.
    pub fn new_game(&mut self) {
        let look = self.look_seed;
        *self = Self::new_with_look(look);
    }

    pub fn validate_and_clamp(&mut self) -> bool {
        if self.schema_version == 0 || self.schema_version > CURRENT_SCHEMA_VERSION {
            return false;
        }
        self.money = self.money.clamp(0, 999_999);
        self.day = self.day.max(1);
        if !self.time.is_finite() || self.time < DAY_START {
            self.time = DAY_START;
        }
        if self.time >= DAY_END {
            self.next_day();
        }
        for v in self.player_pos.iter_mut() {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        self.inv.retain(|_, qty| *qty > 0);
        self.buffs.clear();
        self.day_ended = false;
        true
    }

    pub fn add_money(&mut self, delta: i32) {
        self.money = (self.money + delta).max(0);
    }

    pub fn spend(&mut self, amount: i32) -> bool {
        if amount <= 0 {
            return true;
        }
        if self.money < amount {
            return false;
        }
        self.money -= amount;
        true
    }

    pub fn item_count(&self, id: &str) -> u32 {
        self.inv.get(id).copied().unwrap_or(0)
    }

    pub fn has_item(&self, id: &str, qty: u32) -> bool {
        self.item_count(id) >= qty
    }

    pub fn add_item(&mut self, id: &str, qty: u32) {
        if qty == 0 {
            return;
        }
        *self.inv.entry(id.to_string()).or_insert(0) += qty;
    }

    pub fn remove_item(&mut self, id: &str, qty: u32) -> bool {
        if qty == 0 {
            return true;
        }
        let cur = self.item_count(id);
        if cur < qty {
            return false;
        }
        if cur == qty {
            self.inv.remove(id);
        } else {
            self.inv.insert(id.to_string(), cur - qty);
        }
        true
    }

    pub fn set_flag(&mut self, key: &str, val: bool) {
        self.flags.insert(key.to_string(), val);
    }

    pub fn get_flag(&self, key: &str) -> bool {
        self.flags.get(key).copied().unwrap_or(false)
    }

    pub fn is_collected(&self, id: &str) -> bool {
        self.collected.iter().any(|c| c == id)
    }

    pub fn mark_collected(&mut self, id: &str) -> bool {
        if self.is_collected(id) {
            return false;
        }
        self.collected.push(id.to_string());
        true
    }

    pub fn is_discovered(&self, id: &str) -> bool {
        self.discovered.iter().any(|d| d == id)
    }

    pub fn discover(&mut self, id: &str) -> bool {
        if self.is_discovered(id) {
            return false;
        }
        self.discovered.push(id.to_string());
        true
    }

    pub fn add_buff(&mut self, name: &str, seconds: f32) {
        let entry = self.buffs.entry(name.to_string()).or_insert(0.0);
        if seconds > *entry {
            *entry = seconds;
        }
    }

    pub fn tick_buffs(&mut self, dt: f32) {
        self.buffs.retain(|_, t| {
            *t -= dt;
            *t > 0.0
        });
    }

    pub fn advance_clock(&mut self, dt: f32) -> (bool, bool) {
        let h0 = self.time.floor() as i32;
        self.time += dt * MINUTES_PER_SECOND / 60.0;
        let hour_changed = (self.time.floor() as i32) != h0;
        let mut just_ended = false;
        if !self.day_ended && self.time >= DAY_END {
            self.day_ended = true;
            just_ended = true;
        }
        (hour_changed, just_ended)
    }

    pub fn next_day(&mut self) {
        self.day += 1;
        self.time = DAY_START;
        self.day_ended = false;
    }

    pub fn clock_text(&self) -> String {
        let hh = self.time.floor() as i32;
        let mm = ((self.time - hh as f32) * 60.0).floor() as i32;
        let h12 = ((hh + 11) % 12) + 1;
        let ampm = if hh >= 12 { "pm" } else { "am" };
        format!("{}:{:02} {}", h12, mm.clamp(0, 59), ampm)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameSettings {
    pub sens: f32,
    pub volume: f32,
    pub invert_y: bool,
    pub fov: f32,
    pub quality: QualityPreset,
}

impl Default for GameSettings {
    fn default() -> Self {
        Self {
            sens: 1.0,
            volume: 0.8,
            invert_y: false,
            fov: 70.0,
            quality: QualityPreset::Medium,
        }
    }
}

impl GameSettings {
    pub fn clamp(&mut self) {
        self.sens = self.sens.clamp(0.1, 5.0);
        self.volume = self.volume.clamp(0.0, 1.0);
        self.fov = self.fov.clamp(40.0, 110.0);
    }
}

pub fn save_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("Geetanagar3D"))
}

pub fn save_path() -> Option<PathBuf> {
    save_dir().map(|d| d.join("save.json"))
}

pub fn settings_path() -> Option<PathBuf> {
    save_dir().map(|d| d.join("settings.json"))
}

pub fn save_to_path(state: &GameState, path: &std::path::Path) -> bool {
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    match serde_json::to_string_pretty(state) {
        Ok(json) => fs::write(path, json).is_ok(),
        Err(_) => false,
    }
}

pub fn load_from_path(path: &std::path::Path) -> Option<GameState> {
    let raw = fs::read_to_string(path).ok()?;
    let mut state: GameState = serde_json::from_str(&raw).ok()?;
    if state.validate_and_clamp() {
        Some(state)
    } else {
        None
    }
}

pub fn save_game(state: &GameState) -> bool {
    save_path().is_some_and(|p| save_to_path(state, &p))
}

pub fn load_game() -> Option<GameState> {
    save_path().and_then(|p| load_from_path(&p))
}

pub fn has_save() -> bool {
    save_path().is_some_and(|p| p.exists())
}

pub fn save_settings(settings: &GameSettings) -> bool {
    let Some(path) = settings_path() else {
        return false;
    };
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    serde_json::to_string_pretty(settings)
        .map(|j| fs::write(path, j).is_ok())
        .unwrap_or(false)
}

pub fn load_settings() -> GameSettings {
    let Some(path) = settings_path() else {
        return GameSettings::default();
    };
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<GameSettings>(&raw).ok())
        .map(|mut s| {
            s.clamp();
            s
        })
        .unwrap_or_default()
}
