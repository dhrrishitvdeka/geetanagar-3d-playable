use crate::nav::{AStarScratch, NavGraph, PathNode};
use crate::player::PlayerState;
use crate::state::{FriendRecord, GameState, QuestStatus};
use crate::traffic::Vehicle;
use crate::world_helpers::{beside_main, find_open, ground_at, nearest_on_main, walkable, wrap_pi};
use geet_data::{hash2, GeoData, Rng, MANDIR};
use geet_world::{ColliderGrid, QualityPreset};
use rustc_hash::FxHashMap;
use std::f32::consts::{PI, TAU};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcKind {
    Named,
    Resident,
    Ambient,
    Spot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcBehavior {
    Idle,
    Wander,
    Companion,
    Pace,
    Patrol,
    Follow,
    Play,
    Vendor,
    Chat,
    Football,
    Dance,
    Sit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NpcIdleState {
    Idle,
    Walk,
    Run,
    Talk,
    Wave,
    Sit,
    Floor,
    Kick,
    Pickup,
    Dance,
}

#[derive(Debug, Clone, Copy)]
pub struct Anchor {
    pub x: f32,
    pub y: f32,
    pub r: f32,
}

#[derive(Debug, Clone)]
pub struct DialogueChoice {
    pub text: String,
    pub value: String,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogueContext {
    None,
    GreetingThenTalk { npc_id: String },
    GiftOffer { npc_id: String, item_id: String },
    ShopMenu { npc_id: String, shop_id: String },
    QuestTalk { npc_id: String, stage: u8 },
    FastTravel { kind: String },
}

#[derive(Debug, Clone)]
pub struct DialogueSession {
    pub speaker: String,
    pub role: String,
    pub lines: Vec<String>,
    pub line_idx: usize,
    pub choices: Vec<DialogueChoice>,
    pub npc_id: Option<String>,
    pub context: DialogueContext,
}

impl DialogueSession {
    pub fn current_text(&self) -> &str {
        self.lines
            .get(self.line_idx)
            .map(|s| s.as_str())
            .unwrap_or("")
    }

    pub fn has_more_lines(&self) -> bool {
        self.line_idx + 1 < self.lines.len()
    }
}

#[derive(Debug, Clone)]
pub struct Npc {
    pub id: String,
    pub name: String,
    pub role: String,
    pub title: String,
    pub kind: NpcKind,
    pub behavior: NpcBehavior,
    pub idle_state: NpcIdleState,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub z_fix: Option<f32>,
    pub vx: f32,
    pub vy: f32,
    pub heading: f32,
    pub hv: f32,
    pub speed: f32,
    pub female: bool,
    pub kid: bool,
    pub gait_phase: f32,
    pub v_walk: f32,
    pub v_run: f32,
    pub run: bool,
    pub anchor: Option<Anchor>,
    pub face_target: Option<[f32; 2]>,
    pub path: Vec<PathNode>,
    pub path_idx: usize,
    pub wait: f32,
    pub kerb_t: f32,
    pub stuck: f32,
    pub stuck_t: f32,
    pub stuck_s: u8,
    pub detour: f32,
    pub detour_t: f32,
    pub dsign: f32,
    pub prog_t: f32,
    pub best_d: f32,
    pub last_wp: Option<[f32; 2]>,
    pub replans: u8,
    pub talking: bool,
    pub dead: bool,
    pub speech_bubble: Option<String>,
    pub speech_t: f32,
    pub shop: Option<String>,
    pub shop_title: Option<String>,
    pub greet: Option<String>,
    pub lines: Vec<String>,
    pub chat: Vec<Vec<String>>,
    pub chat_turn: usize,
    pub t1: f32,
    pub t2: f32,
    pub has_w: bool,
    pub wp_x: f32,
    pub wp_y: f32,
    pub pause: f32,
    pub meet_cd: f32,
    pub partner_idx: Option<usize>,
    pub comp_idx: Option<usize>,
    pub lead_idx: Option<usize>,
    pub side: f32,
    pub grudge: f32,
    pub greet_cd: f32,
    pub flinch_t: f32,
    pub bump_cd: f32,
    pub team: Option<u8>,
    pub fpos: u8, // 0=keep, 1=def, 2=att
    pub fside: f32,
    pub kick_t: f32,
    pub kick_in: f32,
    pub kick_ang: f32,
    pub kick_v: f32,
    pub kick_lift: f32,
    pub cel: f32,
    pub sx: Option<f32>,
    pub sy: Option<f32>,
    pub spot_id: Option<usize>,
    pub look_seed: u32,
}

impl Npc {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        role: impl Into<String>,
        title: impl Into<String>,
        kind: NpcKind,
        x: f32,
        y: f32,
        z: f32,
        heading: f32,
    ) -> Self {
        let id = id.into();
        let look_seed = {
            let mut h: u32 = 0x811c_9dc5;
            for b in id.as_bytes() {
                h ^= *b as u32;
                h = h.wrapping_mul(0x0100_0193);
            }
            if h == 0 { 1 } else { h }
        };
        Self {
            id,
            name: name.into(),
            role: role.into(),
            title: title.into(),
            kind,
            behavior: NpcBehavior::Idle,
            idle_state: NpcIdleState::Idle,
            x,
            y,
            z,
            z_fix: None,
            vx: 0.0,
            vy: 0.0,
            heading,
            hv: 0.0,
            speed: 0.0,
            female: false,
            kid: false,
            gait_phase: 0.0,
            v_walk: 1.3,
            v_run: 3.2,
            run: false,
            anchor: None,
            face_target: None,
            path: Vec::new(),
            path_idx: 0,
            wait: 0.0,
            kerb_t: 0.0,
            stuck: 0.0,
            stuck_t: 0.0,
            stuck_s: 0,
            detour: 0.0,
            detour_t: 0.0,
            dsign: 1.0,
            prog_t: 0.0,
            best_d: 1e9,
            last_wp: None,
            replans: 0,
            talking: false,
            dead: false,
            speech_bubble: None,
            speech_t: 0.0,
            shop: None,
            shop_title: None,
            greet: None,
            lines: Vec::new(),
            chat: Vec::new(),
            chat_turn: 0,
            t1: 0.0,
            t2: 0.0,
            has_w: false,
            wp_x: x,
            wp_y: y,
            pause: 0.0,
            meet_cd: 3.0,
            partner_idx: None,
            comp_idx: None,
            lead_idx: None,
            side: 0.78,
            grudge: 0.0,
            greet_cd: 5.0,
            flinch_t: 0.0,
            bump_cd: 0.0,
            team: None,
            fpos: 0,
            fside: 1.0,
            kick_t: 0.0,
            kick_in: 0.0,
            kick_ang: 0.0,
            kick_v: 0.0,
            kick_lift: 0.0,
            cel: 0.0,
            sx: None,
            sy: None,
            spot_id: None,
            look_seed,
        }
    }

    pub fn label(&self) -> String {
        if self.title.is_empty() {
            format!("Talk to {}", self.name)
        } else {
            format!("Talk to {} ({})", self.name, self.title)
        }
    }
}

/// Zero-allocation spatial hash for fast NPC neighbour queries.
pub struct NpcSpatialHash {
    head: Vec<i32>,
    next: Vec<i32>,
    stamp: Vec<u32>,
    cur_stamp: u32,
    pub query_buf: Vec<usize>,
    cell_size: f32,
}

impl NpcSpatialHash {
    pub fn new(buckets: usize, max_npcs: usize, cell_size: f32) -> Self {
        Self {
            head: vec![-1; buckets.next_power_of_two()],
            next: vec![-1; max_npcs],
            stamp: vec![0; max_npcs],
            cur_stamp: 0,
            query_buf: Vec::with_capacity(64),
            cell_size,
        }
    }

    #[inline]
    fn hash_cell(&self, cx: i32, cy: i32) -> usize {
        let h = ((cx.wrapping_mul(73856093)) ^ (cy.wrapping_mul(19349663))) as usize;
        h & (self.head.len() - 1)
    }

    pub fn rebuild(&mut self, npcs: &[Npc]) {
        self.head.fill(-1);
        if self.next.len() < npcs.len() {
            self.next.resize(npcs.len(), -1);
            self.stamp.resize(npcs.len(), 0);
        }
        for (i, n) in npcs.iter().enumerate() {
            if n.dead {
                continue;
            }
            let cx = (n.x / self.cell_size).floor() as i32;
            let cy = (n.y / self.cell_size).floor() as i32;
            let h = self.hash_cell(cx, cy);
            self.next[i] = self.head[h];
            self.head[h] = i as i32;
        }
    }

    pub fn query(&mut self, x: f32, y: f32, r: f32, npcs: &[Npc]) {
        self.query_buf.clear();
        self.cur_stamp = self.cur_stamp.wrapping_add(1);
        if self.cur_stamp == 0 {
            self.stamp.fill(0);
            self.cur_stamp = 1;
        }
        let x0 = ((x - r) / self.cell_size).floor() as i32;
        let x1 = ((x + r) / self.cell_size).floor() as i32;
        let y0 = ((y - r) / self.cell_size).floor() as i32;
        let y1 = ((y + r) / self.cell_size).floor() as i32;
        for cx in x0..=x1 {
            for cy in y0..=y1 {
                let mut j = self.head[self.hash_cell(cx, cy)];
                while j >= 0 {
                    let idx = j as usize;
                    j = self.next[idx];
                    if self.stamp[idx] == self.cur_stamp || npcs[idx].dead {
                        continue;
                    }
                    self.stamp[idx] = self.cur_stamp;
                    self.query_buf.push(idx);
                }
            }
        }
    }
}

pub fn ambient_target_for_quality(q: QualityPreset) -> usize {
    match q {
        QualityPreset::Low => 42,
        QualityPreset::Medium => 80,
        QualityPreset::High => 136,
    }
}

// ---------- Friendship system ----------
pub const QUEST_BONDS: &[(&str, &[(&str, i32)])] = &[
    ("morning_sah", &[("dadu", 8), ("bina", 3)]),
    ("rongali_bihu", &[("nabin", 8), ("dadu", 4)]),
    ("puja_flowers", &[("purohit", 8), ("jonali", 3)]),
    ("scooter_errand", &[("khagen", 8), ("mamoni", 2)]),
    ("lost_ball", &[("rinku", 8)]),
    ("football_match", &[("rinku", 6), ("moni", 4), ("bablu", 4)]),
    ("pori", &[("raju", 8)]),
    ("eyes_on_city", &[("kakati", 8)]),
    ("photo_walk", &[("anjali", 8)]),
    ("parcel_run", &[("dipen", 2)]),
];

pub fn likes_for<'a>(id: &str, role: &str) -> &'static [&'static str] {
    match id {
        "dadu" => &["lal_sah", "pitha", "newspaper"],
        "bina" => &["marigold", "cake"],
        "nabin" => &["pitha", "jalebi"],
        "purohit" => &["marigold", "banana"],
        "jonali" => &["cake", "jalebi"],
        "khagen" => &["samosa", "jalebi"],
        "mamoni" => &["cake", "pitha"],
        "rupa" => &["banana", "cake"],
        "hari" => &["lal_sah", "samosa"],
        "raju" => &["lal_sah", "samosa"],
        "dipen" => &["samosa", "water"],
        "bahadur" => &["doodh_sah", "biscuits"],
        "kakati" => &["newspaper", "lal_sah"],
        "anjali" => &["cake", "jalebi"],
        "bhaiti" => &["lal_sah", "samosa"],
        "rinku" | "moni" | "bablu" => &["jalebi", "cake", "biscuits"],
        _ => match role {
            "elder" => &["pitha", "lal_sah"],
            "kid" => &["jalebi", "cake"],
            "student" => &["cake", "jalebi"],
            _ => &["pitha", "lal_sah", "samosa"],
        },
    }
}

pub fn perk_for(id: &str) -> Option<&'static str> {
    match id {
        "bina" => Some("lal_sah"),
        "hari" => Some("banana"),
        "mamoni" => Some("biscuits"),
        "rupa" => Some("samosa"),
        "jonali" => Some("marigold"),
        "khagen" => Some("newspaper"),
        "dadu" => Some("pitha"),
        _ => None,
    }
}

pub fn friend_level(state: &GameState, id: &str) -> u8 {
    state.friends.get(id).map(|f| f.level()).unwrap_or(0)
}

pub fn bond(
    state: &mut GameState,
    id: &str,
    name: &str,
    title: &str,
    pts: i32,
) -> (u8, Option<String>) {
    let rec = state
        .friends
        .entry(id.to_string())
        .or_insert_with(|| FriendRecord::new(name, title));
    let before = rec.level();
    rec.points = (rec.points + pts).max(0);
    let after = rec.level();
    let msg = if after > before {
        Some(match after {
            3 => format!("{} counts you as a close friend now.", rec.name),
            2 => format!("{} counts you as a friend now.", rec.name),
            _ => format!("{} knows you now.", rec.name),
        })
    } else {
        None
    };
    (after, msg)
}

pub fn apply_quest_bonds(
    state: &mut GameState,
    quest_id: &str,
    npcs: &[Npc],
) -> Vec<String> {
    let mut notes = Vec::new();
    for (qid, bonds) in QUEST_BONDS {
        if *qid == quest_id {
            for (who, pts) in *bonds {
                let (name, title) = npcs
                    .iter()
                    .find(|n| n.id == *who)
                    .map(|n| (n.name.as_str(), n.title.as_str()))
                    .unwrap_or((*who, ""));
                let (_, msg) = bond(state, who, name, title, *pts);
                if let Some(m) = msg {
                    notes.push(m);
                }
            }
        }
    }
    notes
}

pub fn address_term(role: &str, lvl: u8, player_female: bool) -> &'static str {
    if role == "elder" || role == "priest" {
        if player_female {
            "aai"
        } else {
            "bopai"
        }
    } else if role == "kid" {
        if player_female {
            "Baideu"
        } else {
            "Dada"
        }
    } else if lvl >= 3 {
        "bondhu"
    } else if player_female {
        "baideu"
    } else {
        "dada"
    }
}

pub fn greet_line(state: &GameState, npc_id: &str, role: &str) -> Option<String> {
    let lvl = friend_level(state, npc_id);
    let female = state
        .wear
        .as_deref()
        .is_some_and(|w| w.contains("mekhela"));
    let t = address_term(role, lvl, female);
    match lvl {
        3..=u8::MAX => Some(format!(
            "There you are, {}! I was just thinking about you.",
            t
        )),
        2 => Some(format!("Ahok, ahok, {}! Good to see you again.", t)),
        1 => Some(format!("Oh, it is you again. Ki khobor, {}?", t)),
        _ => None,
    }
}

pub fn pass_greeting(state: &GameState, npc: &Npc, rng: &mut Rng) -> Option<String> {
    if npc.kind != NpcKind::Named && npc.kind != NpcKind::Resident {
        return None;
    }
    let lvl = friend_level(state, &npc.id);
    let female = state
        .wear
        .as_deref()
        .is_some_and(|w| w.contains("mekhela"));
    let t = address_term(&npc.role, lvl, female);
    if lvl >= 2 {
        let k = (rng.next_f32() * 3.0) as usize;
        Some(match k % 3 {
            0 => format!("Ki khobor, {}!", t),
            1 => format!("Hoi, {}! Bhal ne?", t),
            _ => format!("Nomoskar, {}!", t),
        })
    } else if lvl == 1 {
        Some(format!("Nomoskar, {}!", t))
    } else {
        None
    }
}

// ---------- Ambient names and dialogue ----------
const NAMES_M: &[&str] = &[
    "Bikash", "Pranjal", "Dipankar", "Bhaskar", "Hiren", "Debajit", "Kaustav", "Manab",
    "Rupjyoti", "Mridul", "Jitu", "Rajib", "Nabajyoti", "Utpal", "Bhabesh", "Dhiraj",
    "Prasanta", "Monoj", "Anup", "Jayanta", "Himangshu", "Ranjit",
];
const NAMES_F: &[&str] = &[
    "Rituparna", "Mousumi", "Pallavi", "Nayanmoni", "Gitanjali", "Ankita", "Bidisha", "Trishna",
    "Kabita", "Manjula", "Dipali", "Runumi", "Priyanka", "Anjana", "Lakhimi", "Mitali",
    "Nirmali", "Parbati",
];
const AMBIENT_LINES: &[&str] = &[
    "Nomoskar! Ki khobor? Nice weather for a walk, no?",
    "Looks like rain is coming. The sky over the Brahmaputra is turning grey.",
    "Hatigarh is jammed again. Every day the same, but where else would the totos go?",
    "Have you had sah yet? Bina Baideu's stall by the park makes the best lal sah.",
    "The boys are playing cricket at the field again. Mind the ball!",
    "Go to the View point at sunset. The whole city turns gold. Bhal lagibo, you will like it.",
    "Bihu is coming, and Ma has started making pitha already. The whole house smells of rice and coconut.",
    "The Brahmaputra looks so calm from the hill today.",
    "I saw someone drop a gamosa near the mandir. Somebody must be looking for it.",
    "Pori the dog hangs around Hatigarh all day. She loves biscuits, you know.",
    "Dipen at the Hatigarh stalls pays for parcel runs, if you want some extra rupees.",
    "They say the View point has binoculars now. You can see all across the city.",
    "Dhire dhire, no? There is no hurry in Geetanagar.",
    "If you get lost, just follow Mother Teresa Road. All of Geetanagar is on it.",
    "Tea first, work second. That is my rule.",
    "Nomoskar! You look like you are exploring. Take your time.",
];
const VENDOR_CALLS: &[&str] = &[
    "Aloo, piyaj! Potatoes, onions, cheap today!",
    "Kol lobo? Fresh bananas!",
    "Bilahi, bilahi! Fresh tomatoes!",
    "Xaak, xaak! Greens from this morning!",
    "Come, come, look. No need to buy!",
];
const ADDA_LINES: &[&str] = &[
    "Ek cup lal sah, kom sini!",
    "Ki khobor, dada? Morning walk done?",
    "Fresh vegetables today, let us check the price.",
    "Traffic at Zoo Road Tiniali is heavy this evening.",
    "One more cup of sah before heading home.",
    "The breeze by the field feels lovely today.",
    "Did you hear the mandir bell this morning?",
];

// ---------- Daily Routines ----------
#[derive(Debug, Clone)]
pub struct RoutineLeg {
    pub at: f32,
    pub to: [f32; 2],
    pub mode: RoutineMode,
    pub behavior: NpcBehavior,
    pub face: Option<[f32; 2]>,
    pub floor: bool,
    pub anchor: Option<Anchor>,
    pub from_bus: bool,
    pub pass: bool,
    pub what: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoutineMode {
    Stay,
    Gone,
    Board,
}

#[derive(Debug, Clone)]
pub struct ResidentPlan {
    pub id: String,
    pub name: String,
    pub female: bool,
    pub role: String,
    pub title: String,
    pub plan_kind: &'static str,
    pub work: &'static str,
    pub school_idx: usize,
    pub home: [f32; 2],
    pub speed: f32,
    pub legs: Vec<RoutineLeg>,
    pub active_npc_id: Option<String>,
    pub active_leg: Option<usize>,
    pub wait_bus: f32,
    pub hide_at: f32,
}

#[derive(Debug, Clone)]
pub struct SpotDef {
    pub id: usize,
    pub x: f32,
    pub y: f32,
    pub h0: f32,
    pub h1: f32,
    pub r: f32,
    pub active: bool,
    pub kind: SpotKind,
}

#[derive(Debug, Clone)]
pub enum SpotKind {
    BihuDancers,
    HatigarhStall(usize),
    BusShelter,
    ViewpointPair,
    ChatPair([&'static str; 2]),
    ParkKids,
    FootballMatch,
    Shopkeeper {
        shop_id: String,
        shop_title: String,
        greet: String,
        chat: String,
        heading: f32,
        z: f32,
        female: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HubKind {
    MorningWalk,
    Bazaar,
    TeaAdda,
}

#[derive(Debug, Clone, Copy)]
struct ActivityHub {
    x: f32,
    y: f32,
    r: f32,
    kind: HubKind,
}

pub struct NpcManager {
    pub spatial: NpcSpatialHash,
    pub scratch: AStarScratch,
    pub target_ambient: usize,
    pub amb_seq: usize,
    pub residents: Vec<ResidentPlan>,
    pub spots: Vec<SpotDef>,
    hubs: Vec<ActivityHub>,
    pub bus_pos: [f32; 2],
    pub bus_face: [f32; 2],
    pub namghar_pos: [f32; 2],
    pub namghar_face: [f32; 2],
    pub photo_pos: [f32; 2],
    pub dance_pos: [f32; 2],
    pub dance_r: f32,
    pub dadu_home: [f32; 2],
    pub anjali_home: [f32; 2],
    named_sched_state: FxHashMap<String, u8>,
    last_time: f32,
    routine_acc: f32,
    call_t: f32,
    greet_t: f32,
}

fn hrs(d: f32, v: f32) -> f32 {
    d * 1.35 / v.max(0.5) / 120.0
}

fn rr(id: &str, k: f32) -> f32 {
    let bytes = id.as_bytes();
    let b0 = bytes.first().copied().unwrap_or(1) as f32;
    let b1 = bytes.last().copied().unwrap_or(1) as f32;
    hash2(
        bytes.len() as f32 * 13.1 + b0 * 0.7 + k * 3.3,
        b1 * 1.9 - k,
    )
}

fn kiosk_side(geo: &GeoData, kx: f32, along: f32) -> ([f32; 2], [f32; 2]) {
    let (_, i) = nearest_on_main(geo, kx, -50.0);
    let p = geo.main_road[i];
    let p0 = geo.main_road[i.saturating_sub(1)];
    let p1 = geo.main_road[(i + 1).min(geo.main_road.len().saturating_sub(1))];
    let tx = p1[0] - p0[0];
    let ty = p1[1] - p0[1];
    let l = tx.hypot(ty).max(1e-5);
    let nx = -ty / l;
    let ny = tx / l;
    let off = p[2] + 1.6;
    (
        [p[0] + nx * off + ny * along, p[1] + ny * off - nx * along],
        [p[0] + ny * along, p[1] - nx * along],
    )
}

fn road_pt(geo: &GeoData, x: f32, side: f32, extra: f32) -> [f32; 2] {
    let (_, i) = nearest_on_main(geo, x, -70.0);
    let hw = geo.main_road[i][2];
    beside_main(geo, x, side, hw + extra).0
}

fn label_xy(geo: &GeoData, text: &str) -> Option<[f32; 2]> {
    geo.labels.iter().find(|l| l.t == text).map(|l| [l.x, l.y])
}

impl NpcManager {
    pub fn spawn_all(
        geo: &GeoData,
        colliders: &ColliderGrid,
        nav: &NavGraph,
        quality: QualityPreset,
        rng: &mut Rng,
    ) -> (Vec<Npc>, Self) {
        let mut npcs = Vec::new();
        let fc = geo.field_center();
        let field_anchor = Anchor {
            x: fc.x,
            y: fc.y,
            r: 14.0,
        };

        let k_khagen = kiosk_side(geo, 24.0, 2.0);
        let k_mamoni = kiosk_side(geo, 31.0, 2.0);
        let k_rupa = kiosk_side(geo, -44.0, 2.0);
        let k_hari = kiosk_side(geo, -37.0, 2.0);
        let tea = road_pt(geo, -121.0, -1.0, 3.95);
        let bus = road_pt(geo, -52.5, -1.0, 1.8);
        let toto = road_pt(geo, -457.0, -1.0, 1.7);
        let flower = {
            let (_, i) = nearest_on_main(geo, 37.75, -50.0);
            let hw = geo.main_road[i][2];
            beside_main(geo, 37.75, 1.0, hw + 1.3).0
        };
        let sbi = label_xy(geo, "SBI Branch Gitanagar").unwrap_or([168.9, -172.2]);
        let school = label_xy(geo, "Geetanagar High School").unwrap_or([-45.0, 24.4]);
        let deck_cx = geo.viewpoint[0];
        let deck_cy = geo.viewpoint[1];

        struct NamedSpec {
            id: &'static str,
            name: &'static str,
            role: &'static str,
            title: &'static str,
            x: f32,
            y: f32,
            exact: bool,
            face: [f32; 2],
            behavior: NpcBehavior,
            anchor_r: f32,
            female: bool,
            kid: bool,
            shop: Option<&'static str>,
            greet: Option<&'static str>,
            lines: &'static [&'static str],
            chat: &'static [&'static [&'static str]],
        }

        let named_specs: &[NamedSpec] = &[
            NamedSpec {
                id: "nabin",
                name: "Nabin Da",
                role: "organiser",
                title: "Bihu committee",
                x: -21.5,
                y: -34.5,
                exact: false,
                face: [-26.0, -45.0],
                behavior: NpcBehavior::Pace,
                anchor_r: 2.5,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Bihu waits for nobody, and neither does the committee."],
                chat: &[
                    &["Rongali Bihu is the spring Bihu, when the new year starts and the fields get ready."],
                    &["My father played the dhol for this field for thirty years. I only organise."],
                    &["The pepa is a buffalo-horn pipe. When you hear it, you will know the Bihu has started."],
                ],
            },
            NamedSpec {
                id: "dadu",
                name: "Dadu",
                role: "elder",
                title: "retired teacher",
                x: -24.5,
                y: -37.5,
                exact: false,
                face: [-24.5, -20.0],
                behavior: NpcBehavior::Sit,
                anchor_r: 1.5,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Mind the cyclists, beta. They never ring the bell."],
                chat: &[
                    &["The field was a swamp when I was your age. We drained it ourselves, with buckets and bad jokes."],
                    &["Every sunrise I count the crows on the wall. Eleven today. A good number."],
                    &["Walk the whole road once, from the mandir to Hatigarh. Then you will know Geetanagar."],
                ],
            },
            NamedSpec {
                id: "bina",
                name: "Bina Baideu",
                role: "vendor",
                title: "tea stall",
                x: tea[0],
                y: tea[1],
                exact: false,
                face: [tea[0], tea[1] + 20.0],
                behavior: NpcBehavior::Vendor,
                anchor_r: 1.2,
                female: true,
                kid: false,
                shop: Some("tea_stall"),
                greet: Some("Ahok, ahok! Lal sah, doodh sah, or something to nibble?"),
                lines: &["Hot tea, hot tea. The kettle never gets cold here."],
                chat: &[
                    &["My lal sah is just tea leaves, water and patience. No milk, a little sugar.", "Half of Geetanagar has a morning that starts at this stall."],
                    &["See that tall water tank over the fence? It is inside the Children's Park. Lovely at sunset."],
                    &["Hatigarh is the big junction far to the west. The totos wait there, and a dog called Pori."],
                ],
            },
            NamedSpec {
                id: "rinku",
                name: "Rinku",
                role: "kid",
                title: "captain of the field",
                x: fc.x + 1.0,
                y: fc.y + 1.0,
                exact: false,
                face: [fc.x + 5.0, fc.y + 2.0],
                behavior: NpcBehavior::Play,
                anchor_r: 14.0,
                female: false,
                kid: true,
                shop: None,
                greet: None,
                lines: &["Pass, pass! Not to the wall!"],
                chat: &[&["Dadu says I should study. I say the goalposts will not guard themselves."]],
            },
            NamedSpec {
                id: "moni",
                name: "Moni",
                role: "kid",
                title: "forward",
                x: fc.x - 4.0,
                y: fc.y + 4.0,
                exact: false,
                face: [fc.x, fc.y],
                behavior: NpcBehavior::Play,
                anchor_r: 14.0,
                female: false,
                kid: true,
                shop: None,
                greet: None,
                lines: &["I scored twice yesterday. Ask anyone."],
                chat: &[&["Rinku always says he is the captain. We voted. Nobody voted."]],
            },
            NamedSpec {
                id: "bablu",
                name: "Bablu",
                role: "kid",
                title: "goalkeeper",
                x: fc.x + 5.0,
                y: fc.y - 4.0,
                exact: false,
                face: [fc.x, fc.y],
                behavior: NpcBehavior::Play,
                anchor_r: 14.0,
                female: false,
                kid: true,
                shop: None,
                greet: None,
                lines: &["I am the goalkeeper. Shoot at me, I dare you."],
                chat: &[&["The goal is seven steps wide. I counted. I stand in the middle and hope."]],
            },
            NamedSpec {
                id: "purohit",
                name: "Purohit Sarma",
                role: "priest",
                title: "priest",
                x: MANDIR.gx - 2.6,
                y: MANDIR.stair_top + 1.8,
                exact: false,
                face: [MANDIR.gx, MANDIR.stair_foot - 12.0],
                behavior: NpcBehavior::Idle,
                anchor_r: 1.5,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Hari Om. Mind your head under the gate."],
                chat: &[&["The bell at the gate is rung to tell the gods someone has arrived. Do not ring it just for fun."]],
            },
            NamedSpec {
                id: "jonali",
                name: "Jonali",
                role: "vendor",
                title: "flower seller",
                x: flower[0],
                y: flower[1],
                exact: false,
                face: [flower[0], flower[1] - 10.0],
                behavior: NpcBehavior::Vendor,
                anchor_r: 1.5,
                female: true,
                kid: false,
                shop: Some("flower_cart"),
                greet: Some("Fresh marigolds this morning! Garlands too, if you need them."),
                lines: &["Flowers for the puja, flowers for the heart."],
                chat: &[
                    &["Marigold for the puja, hibiscus for the goddess. The mandir is right behind me, up the steps."],
                    &["The flowers come from Narengi at five in the morning, straight off the first bus."],
                ],
            },
            NamedSpec {
                id: "khagen",
                name: "Khagen Da",
                role: "vendor",
                title: "pan and tea",
                x: k_khagen.0[0],
                y: k_khagen.0[1],
                exact: false,
                face: k_khagen.1,
                behavior: NpcBehavior::Vendor,
                anchor_r: 1.5,
                female: false,
                kid: false,
                shop: Some("pan_tea"),
                greet: Some("Ki khobor? Pan, tea, the morning paper. What will it be?"),
                lines: &["The whole news of Geetanagar passes through this kiosk."],
                chat: &[
                    &["I read every newspaper before I sell it. That is not stealing, that is quality control."],
                    &["People who borrow my scooter bring it back with the tank fuller than before. I only lend to people I trust."],
                ],
            },
            NamedSpec {
                id: "mamoni",
                name: "Mamoni Baideu",
                role: "vendor",
                title: "store",
                x: k_mamoni.0[0],
                y: k_mamoni.0[1],
                exact: false,
                face: k_mamoni.1,
                behavior: NpcBehavior::Vendor,
                anchor_r: 1.5,
                female: true,
                kid: false,
                shop: Some("store"),
                greet: Some("Come, come. Soap, biscuits, matchboxes, if it exists I have it."),
                lines: &["If I do not have it, nobody has it."],
                chat: &[
                    &["Khagen Da next door lends his scooter to people he trusts. Do not tell him I said so."],
                    &["Biscuits are the best thing for a dog, and for a person with a long walk ahead."],
                ],
            },
            NamedSpec {
                id: "rupa",
                name: "Rupa Khuri",
                role: "vendor",
                title: "snacks",
                x: k_rupa.0[0],
                y: k_rupa.0[1],
                exact: false,
                face: k_rupa.1,
                behavior: NpcBehavior::Vendor,
                anchor_r: 1.5,
                female: true,
                kid: false,
                shop: Some("snacks"),
                greet: Some("Garom garom! Samosa, jalebi, whatever is hot."),
                lines: &["Eat while it is hot. Cold samosa is a sad samosa."],
                chat: &[
                    &["Pitha on festival days, samosa on every other day. The dog at Hatigarh gets the crumbs, but samosa is too spicy for her. Take her biscuits."],
                ],
            },
            NamedSpec {
                id: "hari",
                name: "Hari",
                role: "vendor",
                title: "fruit seller",
                x: k_hari.0[0],
                y: k_hari.0[1],
                exact: false,
                face: k_hari.1,
                behavior: NpcBehavior::Vendor,
                anchor_r: 1.5,
                female: false,
                kid: false,
                shop: Some("fruits"),
                greet: Some("Fresh fruit, fresh fruit! Bananas from the village, small and sweet."),
                lines: &["A banana before a long walk. Doctor's advice. Hari's doctor."],
                chat: &[
                    &["A banana a day keeps your legs from giving up. I made that up, but it works."],
                ],
            },
            NamedSpec {
                id: "raju",
                name: "Raju",
                role: "driver",
                title: "toto driver",
                x: toto[0],
                y: toto[1],
                exact: false,
                face: [toto[0], toto[1] + 8.0],
                behavior: NpcBehavior::Idle,
                anchor_r: 2.0,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Toto, toto! Cheaper than a taxi, quieter than an auto."],
                chat: &[
                    &["Hop onto one of the totos at the stand and ride down the road. It is slow, but you see everything."],
                    &["The dog by the stalls is Pori. She knows my toto from the sound of the horn."],
                ],
            },
            NamedSpec {
                id: "dipen",
                name: "Dipen",
                role: "courier",
                title: "parcel dispatcher",
                x: -492.0,
                y: -55.3,
                exact: false,
                face: [-480.0, -55.3],
                behavior: NpcBehavior::Idle,
                anchor_r: 1.5,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Parcels! Anything that goes anywhere in Geetanagar goes through me."],
                chat: &[&["Faster means more money. Late means less money. Slow means no money. Simple maths."]],
            },
            NamedSpec {
                id: "bahadur",
                name: "Bahadur",
                role: "guard",
                title: "SBI guard",
                x: sbi[0] - 10.0,
                y: sbi[1] + 7.0,
                exact: false,
                face: sbi,
                behavior: NpcBehavior::Pace,
                anchor_r: 3.0,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Good morning. The bank opens at ten."],
                chat: &[
                    &["Eleven years on this door. I know the regulars by their footsteps."],
                    &["Anything for the bank comes straight to me, please. No stopping to chat on the way."],
                ],
            },
            NamedSpec {
                id: "kakati",
                name: "Kakati Khura",
                role: "elder",
                title: "retired surveyor",
                x: deck_cx + 3.0,
                y: deck_cy - 1.0,
                exact: true,
                face: [deck_cx + 3.0, deck_cy - 30.0],
                behavior: NpcBehavior::Sit,
                anchor_r: 1.0,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Forty years with a measuring chain. This view is the best day of the job."],
                chat: &[
                    &["From up here you can see the whole of Geetanagar. That is why I sit here every morning."],
                    &["I measured half these roads with a chain and two assistants. The hill looked smaller then."],
                ],
            },
            NamedSpec {
                id: "anjali",
                name: "Anjali",
                role: "student",
                title: "college student",
                x: school[0] + 8.0,
                y: school[1] - 9.0,
                exact: false,
                face: school,
                behavior: NpcBehavior::Wander,
                anchor_r: 8.0,
                female: true,
                kid: false,
                shop: None,
                greet: None,
                lines: &["I could take a hundred photos here and still miss the best one."],
                chat: &[&["I am putting together a project on how the neighbourhood looks. A proper photograph is harder than it seems."]],
            },
            NamedSpec {
                id: "bhaiti",
                name: "Bhaiti",
                role: "conductor",
                title: "bus conductor",
                x: bus[0],
                y: bus[1],
                exact: false,
                face: [bus[0], bus[1] + 12.0],
                behavior: NpcBehavior::Idle,
                anchor_r: 1.5,
                female: false,
                kid: false,
                shop: None,
                greet: None,
                lines: &["Paltan Bazar, Maligaon, Jalukbari! Ek-dom fast!"],
                chat: &[
                    &["Paltan Bazar, Maligaon, Jalukbari, Beltola: all the buses go down this road. Ask anyone, they all know me."],
                    &["The 6:30 bus is never at 6:30. I am only the conductor. I do not control time."],
                ],
            },
        ];

        let mut dadu_home = [-24.5, -37.5];
        let mut anjali_home = [school[0] + 8.0, school[1] - 9.0];

        for sp in named_specs {
            let [x, y] = if sp.exact {
                [sp.x, sp.y]
            } else {
                find_open(geo, colliders, sp.x, sp.y)
            };
            let z = ground_at(geo, x, y);
            let heading = (sp.face[1] - y).atan2(sp.face[0] - x);
            let mut npc = Npc::new(
                sp.id,
                sp.name,
                sp.role,
                sp.title,
                NpcKind::Named,
                x,
                y,
                z,
                heading,
            );
            npc.behavior = sp.behavior;
            npc.idle_state = if sp.behavior == NpcBehavior::Sit {
                NpcIdleState::Sit
            } else {
                NpcIdleState::Idle
            };
            npc.female = sp.female;
            npc.kid = sp.kid;
            npc.v_walk = if sp.id == "dadu" { 0.9 } else { 1.25 };
            npc.anchor = if sp.anchor_r > 3.0 && sp.kid {
                Some(field_anchor)
            } else {
                Some(Anchor {
                    x,
                    y,
                    r: sp.anchor_r,
                })
            };
            npc.shop = sp.shop.map(|s| s.to_string());
            npc.greet = sp.greet.map(|s| s.to_string());
            npc.lines = sp.lines.iter().map(|s| s.to_string()).collect();
            npc.chat = sp
                .chat
                .iter()
                .map(|grp| grp.iter().map(|s| s.to_string()).collect())
                .collect();
            if sp.id == "dadu" {
                dadu_home = [x, y];
            } else if sp.id == "anjali" {
                anjali_home = [x, y];
            }
            npcs.push(npc);
        }

        // Routine hubs
        let (_, bi) = nearest_on_main(geo, -57.0, -74.0);
        let (bs, _) = beside_main(geo, -57.0, -1.0, geo.main_road[bi][2] + 2.3);
        let road = geo.main_road[bi];
        let ng = label_xy(geo, "Sarbojonin Namghar").unwrap_or([-100.0, 115.0]);
        let namghar_pos = find_open(geo, colliders, ng[0], ng[1] - 6.0);
        let pb = [
            school[0] + (fc.x - school[0]) * 0.45,
            school[1] + (fc.y - school[1]) * 0.45,
        ];
        let photo_open = find_open(geo, colliders, pb[0], pb[1]);
        let photo_pos = if let Some(k) = nav.nearest_node(photo_open[0], photo_open[1], |_, _| true) {
            [nav.nodes[k].x, nav.nodes[k].y]
        } else {
            photo_open
        };

        let schools = [
            label_xy(geo, "Geetanagar High School").unwrap_or([-45.0, 24.0]),
            label_xy(geo, "Geetanagar LP School").unwrap_or([-68.0, 16.0]),
            label_xy(geo, "Kanya Mahavidyalaya").unwrap_or([-79.0, 84.0]),
        ];

        // Residents
        let residents_raw: &[(&str, &str, bool, &str, &str, &'static str, &'static str, usize)] = &[
            ("r_pranab", "Pranab", false, "office", "bank clerk", "commute", "the bank in Paltan Bazar", 0),
            ("r_nilima", "Nilima", true, "office", "nurse", "commute", "the hospital in Bhangagarh", 0),
            ("r_gautam", "Gautam", false, "office", "clerk", "commute", "the secretariat at Dispur", 0),
            ("r_ritu", "Ritu", true, "office", "teacher", "commute", "a school in Maligaon", 0),
            ("r_arup", "Arup", false, "commuter", "shop assistant", "commute", "a cloth shop in Fancy Bazar", 0),
            ("r_mitu", "Mitu", true, "student", "college student", "school", "", 2),
            ("r_pinky", "Pinky", true, "student", "student", "school", "", 0),
            ("r_bubu", "Bubu", false, "student", "student", "school", "", 0),
            ("r_babul", "Babul", false, "kid", "schoolboy", "kid", "", 1),
            ("r_bornali", "Bornali", true, "mekhela", "neighbour", "market", "", 0),
            ("r_jyoti", "Jyoti", true, "sari", "neighbour", "market", "", 0),
            ("r_kamal", "Kamal", false, "shopper", "neighbour", "market", "", 0),
            ("r_hemen", "Hemen Khura", false, "elder", "retired", "elder", "", 0),
            ("r_rajen", "Rajen Khura", false, "elder", "retired postmaster", "elder", "", 0),
            ("r_dolly", "Dolly Pehi", true, "elder", "retired", "elder", "", 0),
        ];

        let mut residents = Vec::with_capacity(residents_raw.len());
        for (idx, &(id, name, female, role, title, plan_kind, work, school_idx)) in
            residents_raw.iter().enumerate()
        {
            let hub = match plan_kind {
                "commute" => bs,
                "school" | "kid" => schools[school_idx],
                "market" => [k_mamoni.0[0], k_mamoni.0[1]],
                _ => namghar_pos,
            };
            let ang = rr(id, 1.0) * TAU;
            let dist = 45.0 + rr(id, 2.0) * 60.0;
            let home = find_open(
                geo,
                colliders,
                hub[0] + ang.cos() * dist,
                hub[1] + ang.sin() * dist,
            );
            let speed = match role {
                "elder" => 0.85,
                "kid" => 1.05,
                _ => 1.15 + rr(id, 3.0) * 0.12,
            };
            let mut r = ResidentPlan {
                id: id.to_string(),
                name: name.to_string(),
                female,
                role: role.to_string(),
                title: title.to_string(),
                plan_kind,
                work,
                school_idx,
                home,
                speed,
                legs: Vec::new(),
                active_npc_id: None,
                active_leg: None,
                wait_bus: 0.0,
                hide_at: 0.0,
            };
            r.legs = build_resident_legs(
                &r,
                idx,
                1,
                bs,
                [road[0], road[1]],
                schools[school_idx],
                namghar_pos,
                ng,
                [k_mamoni.0[0], k_mamoni.0[1]],
                [tea[0], tea[1]],
                nav,
            );
            residents.push(r);
        }

        // Fixed spots (Bihu dancers, Hatigarh stalls, bus shelter, viewpoint, chat pairs, football kids, shopkeepers)
        let mut spots = Vec::new();
        let mut sid = 0;
        let dance_pos = [-26.4, -28.7];
        let dance_r = 4.6;
        spots.push(SpotDef {
            id: sid,
            x: dance_pos[0],
            y: dance_pos[1],
            h0: 16.5,
            h1: 18.5,
            r: 120.0,
            active: false,
            kind: SpotKind::BihuDancers,
        });
        sid += 1;

        for k in 1..9 {
            spots.push(SpotDef {
                id: sid,
                x: -489.3,
                y: -60.2 + k as f32 * 2.45,
                h0: 6.0,
                h1: 18.5,
                r: 200.0,
                active: false,
                kind: SpotKind::HatigarhStall(k),
            });
            sid += 1;
        }
        spots.push(SpotDef {
            id: sid,
            x: bs[0],
            y: bs[1],
            h0: 7.0,
            h1: 18.0,
            r: 200.0,
            active: false,
            kind: SpotKind::BusShelter,
        });
        sid += 1;
        spots.push(SpotDef {
            id: sid,
            x: 78.0,
            y: 197.0,
            h0: 8.0,
            h1: 18.0,
            r: 200.0,
            active: false,
            kind: SpotKind::ViewpointPair,
        });
        sid += 1;

        let zoo_tiniali = label_xy(geo, "Zoo Road Tiniali").unwrap_or([-1253.7, 209.1]);
        let narikalbari = label_xy(geo, "Narikalbari").unwrap_or([-960.0, -320.0]);
        let mt_bazaar = beside_main(geo, 27.5, 1.0, 1.8).0;

        for (px, py, h0, h1, roles) in [
            (-110.0, -88.0, 6.5_f32, 21.0_f32, ["mekhela", "sari"]),
            (-456.0, -66.0, 6.5, 21.0, ["commuter", "elder"]),
            (28.0, -49.0, 6.5, 21.0, ["shopper", "office"]),
            (-60.0, -60.0, 6.5, 21.0, ["elder", "elder"]),
            (fc.x + 24.0, geo.field[1] - 5.0, 5.5, 20.5, ["commuter", "phone"]),
            (MANDIR.gx + 5.0, MANDIR.stair_foot - 3.5, 5.5, 21.0, ["elder", "mekhela"]),
            (tea[0] + 3.2, tea[1] + 2.0, 6.0, 21.0, ["commuter", "elder"]),
            (fc.x - 18.0, geo.field[1] - 4.5, 5.5, 20.5, ["jogger", "elder"]),
            (mt_bazaar[0], mt_bazaar[1], 9.0, 21.0, ["shopper", "sari"]),
            (zoo_tiniali[0], zoo_tiniali[1], 7.0, 21.0, ["office", "shopper"]),
            (narikalbari[0], narikalbari[1], 6.5, 21.0, ["shopper", "commuter"]),
        ] {
            let open_pt = find_open(geo, colliders, px, py);
            spots.push(SpotDef {
                id: sid,
                x: open_pt[0],
                y: open_pt[1],
                h0,
                h1,
                r: 200.0,
                active: false,
                kind: SpotKind::ChatPair(roles),
            });
            sid += 1;
        }

        // 3-a-side kids football match on the field
        spots.push(SpotDef {
            id: sid,
            x: fc.x,
            y: fc.y,
            h0: 6.5,
            h1: 18.0,
            r: 200.0,
            active: false,
            kind: SpotKind::FootballMatch,
        });
        sid += 1;

        spots.push(SpotDef {
            id: sid,
            x: -105.0,
            y: -100.0,
            h0: 7.0,
            h1: 18.0,
            r: 200.0,
            active: false,
            kind: SpotKind::ParkKids,
        });
        sid += 1;

        // Shopkeepers from storefront_profiles
        for (&b_idx, prof) in &geo.storefront_profiles {
            if let Some(b) = geo.buildings.get(b_idx) {
                if b.p.len() < 3 {
                    continue;
                }
                let cx: f32 = b.p.iter().map(|p| p[0]).sum::<f32>() / b.p.len() as f32;
                let cy: f32 = b.p.iter().map(|p| p[1]).sum::<f32>() / b.p.len() as f32;
                let (mr_y, _) = geo.main_road_at(cx);
                let heading = if mr_y > cy { PI * 0.5 } else { -PI * 0.5 };
                let z = ground_at(geo, cx, cy);
                let lbl_low = prof.label.to_lowercase();
                let sells = if lbl_low.contains("cloth") || lbl_low.contains("dress") || lbl_low.contains("boutique") || lbl_low.contains("garment") {
                    "dresses"
                } else if lbl_low.contains("sweet") || lbl_low.contains("mithai") {
                    "sweet_shop"
                } else if lbl_low.contains("bak") || lbl_low.contains("cake") {
                    "bakery"
                } else if lbl_low.contains("tea") || lbl_low.contains("chai") {
                    "tea_shop"
                } else if lbl_low.contains("hotel") || lbl_low.contains("dhaba") || lbl_low.contains("restaur") {
                    "hotel"
                } else if lbl_low.contains("fruit") {
                    "fruit_shop"
                } else if lbl_low.contains("book") || lbl_low.contains("paper") || lbl_low.contains("station") {
                    "books"
                } else {
                    "grocery"
                };
                if false { let _unused = match prof.board.as_str() {
                    "cloth" | "dresses" => "dresses",
                    "sweets" => "sweet_shop",
                    "bakery" => "bakery",
                    "tea" => "tea_shop",
                    "hotel" => "hotel",
                    "grocery" => "grocery",
                    "fruit" => "fruit_shop",
                    "paper" => "books",
                    _ => "grocery",
                }; }
                spots.push(SpotDef {
                    id: sid,
                    x: cx,
                    y: cy,
                    h0: 7.0,
                    h1: 18.0,
                    r: 60.0,
                    active: false,
                    kind: SpotKind::Shopkeeper {
                        shop_id: sells.to_string(),
                        shop_title: prof.label.clone(),
                        greet: "Nomoskar! Come in, look around.".to_string(),
                        chat: "Business is steady today. Let me know if you need anything."
                            .to_string(),
                        heading,
                        z,
                        female: (b_idx % 3) == 0,
                    },
                });
                sid += 1;
            }
        }

        // Activity hubs for time-of-day weighted bazaar browsing, tea-stall adda, and morning walks
        let mut hubs: Vec<ActivityHub> = vec![
            ActivityHub { x: fc.x - 16.0, y: geo.field[1] - 3.5, r: 10.0, kind: HubKind::MorningWalk },
            ActivityHub { x: fc.x + 18.0, y: geo.field[1] - 3.5, r: 10.0, kind: HubKind::MorningWalk },
            ActivityHub { x: fc.x, y: geo.field[3] + 3.0, r: 10.0, kind: HubKind::MorningWalk },
            ActivityHub { x: MANDIR.gx, y: MANDIR.stair_foot - 3.0, r: 9.0, kind: HubKind::MorningWalk },
            ActivityHub { x: MANDIR.gx + 6.0, y: MANDIR.stair_foot - 2.5, r: 8.5, kind: HubKind::MorningWalk },
            ActivityHub { x: tea[0], y: tea[1], r: 7.5, kind: HubKind::TeaAdda },
            ActivityHub { x: k_khagen.0[0], y: k_khagen.0[1], r: 7.0, kind: HubKind::TeaAdda },
            ActivityHub { x: bs[0], y: bs[1], r: 7.5, kind: HubKind::TeaAdda },
            ActivityHub { x: k_mamoni.0[0], y: k_mamoni.0[1], r: 7.0, kind: HubKind::Bazaar },
            ActivityHub { x: k_rupa.0[0], y: k_rupa.0[1], r: 7.0, kind: HubKind::Bazaar },
            ActivityHub { x: k_hari.0[0], y: k_hari.0[1], r: 7.0, kind: HubKind::Bazaar },
            ActivityHub { x: flower[0], y: flower[1], r: 6.5, kind: HubKind::Bazaar },
            ActivityHub { x: -487.5, y: -52.0, r: 10.0, kind: HubKind::Bazaar },
            ActivityHub { x: -487.5, y: -45.0, r: 10.0, kind: HubKind::Bazaar },
            ActivityHub { x: zoo_tiniali[0], y: zoo_tiniali[1], r: 12.0, kind: HubKind::Bazaar },
            ActivityHub { x: zoo_tiniali[0] + 10.0, y: zoo_tiniali[1] - 6.0, r: 9.0, kind: HubKind::TeaAdda },
            ActivityHub { x: narikalbari[0], y: narikalbari[1], r: 12.0, kind: HubKind::Bazaar },
            ActivityHub { x: narikalbari[0] + 8.0, y: narikalbari[1] + 5.0, r: 9.0, kind: HubKind::TeaAdda },
        ];
        let mut storefront_hubs = 0usize;
        for sp in &spots {
            if matches!(sp.kind, SpotKind::Shopkeeper { .. }) && storefront_hubs < 18 {
                let too_close = hubs.iter().any(|h| (h.x - sp.x).hypot(h.y - sp.y) < 12.0);
                if !too_close {
                    hubs.push(ActivityHub {
                        x: sp.x,
                        y: sp.y,
                        r: 7.5,
                        kind: HubKind::Bazaar,
                    });
                    storefront_hubs += 1;
                }
            }
        }

        let target_ambient = ambient_target_for_quality(quality);
        let mut mgr = Self {
            spatial: NpcSpatialHash::new(2048, 512, 3.0),
            scratch: AStarScratch::default(),
            target_ambient,
            amb_seq: 0,
            residents,
            spots,
            hubs,
            bus_pos: bs,
            bus_face: [road[0], road[1]],
            namghar_pos,
            namghar_face: ng,
            photo_pos,
            dance_pos,
            dance_r,
            dadu_home,
            anjali_home,
            named_sched_state: FxHashMap::default(),
            last_time: 7.0,
            routine_acc: 0.0,
            call_t: 4.0,
            greet_t: 8.0,
        };

        // Initial ambient walkers/joggers around spawn
        let start_pos = [-24.5_f32, -39.0_f32];
        for _ in 0..target_ambient {
            mgr.spawn_ambient(
                geo,
                colliders,
                nav,
                start_pos[0],
                start_pos[1],
                7.0,
                true,
                &mut npcs,
                rng,
            );
        }

        (npcs, mgr)
    }

    fn pick_weighted_hub(
        &self,
        ox: f32,
        oy: f32,
        min_d: f32,
        max_d: f32,
        hour: f32,
        rng: &mut Rng,
    ) -> Option<ActivityHub> {
        let mut total = 0.0_f32;
        for h in &self.hubs {
            let d = (h.x - ox).hypot(h.y - oy);
            if d >= min_d && d <= max_d {
                total += hub_time_weight(h.kind, hour);
            }
        }
        if total <= 0.0 {
            return None;
        }
        let mut r = rng.next_f32() * total;
        for h in &self.hubs {
            let d = (h.x - ox).hypot(h.y - oy);
            if d >= min_d && d <= max_d {
                r -= hub_time_weight(h.kind, hour);
                if r <= 0.0 {
                    return Some(*h);
                }
            }
        }
        None
    }

    fn nearest_hub(&self, x: f32, y: f32) -> Option<(ActivityHub, f32)> {
        let mut best: Option<(ActivityHub, f32)> = None;
        for h in &self.hubs {
            let d = (h.x - x).hypot(h.y - y);
            if d <= h.r && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((*h, d));
            }
        }
        best
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_ambient(
        &mut self,
        geo: &GeoData,
        colliders: &ColliderGrid,
        nav: &NavGraph,
        px: f32,
        py: f32,
        hour: f32,
        initial: bool,
        npcs: &mut Vec<Npc>,
        rng: &mut Rng,
    ) -> bool {
        let role = roll_role(hour, rng);
        let (min_d, max_d) = if initial { (14.0, 200.0) } else { (95.0, 195.0) };
        let mut raw_pt = if rng.next_f32() < 0.45 {
            self.pick_weighted_hub(px, py, min_d, max_d, hour, rng)
                .and_then(|hub| {
                    let ang = rng.next_f32() * TAU;
                    let off = 1.5 + rng.next_f32() * (hub.r * 0.7);
                    let hx = hub.x + ang.cos() * off;
                    let hy = hub.y + ang.sin() * off;
                    nav.nearest_node(hx, hy, |_, _| true)
                        .map(|ni| (nav.nodes[ni].x, nav.nodes[ni].y))
                })
        } else {
            None
        };
        if raw_pt.is_none() {
            raw_pt = nav.random_point(rng, px, py, min_d, max_d).map(|(x, y, _)| (x, y));
        }
        let Some(mut pt) = raw_pt else {
            return false;
        };
        let look_seed = (rng.next_f32() * (u32::MAX as f32)) as u32;
        let side_sign = if let Some((_, _, dy)) = on_main_asphalt(geo, pt.0, pt.1) {
            if dy >= 0.0 { 1.0 } else { -1.0 }
        } else if rng.next_f32() < 0.5 {
            1.0
        } else {
            -1.0
        };
        if on_main_asphalt(geo, pt.0, pt.1).is_some() {
            if let Some(fp) = footpath_shoulder_point(geo, colliders, pt.0, pt.1, side_sign, look_seed) {
                pt = (fp[0], fp[1]);
            }
        }
        let female = rng.next_f32() < 0.45;
        let name = if female {
            NAMES_F[(rng.next_f32() * NAMES_F.len() as f32) as usize % NAMES_F.len()]
        } else {
            NAMES_M[(rng.next_f32() * NAMES_M.len() as f32) as usize % NAMES_M.len()]
        };
        let id = format!("amb{}", self.amb_seq);
        self.amb_seq += 1;
        let z = ground_at(geo, pt.0, pt.1);
        let mut n = Npc::new(
            id,
            name,
            role,
            role_label(role),
            NpcKind::Ambient,
            pt.0,
            pt.1,
            z,
            rng.next_f32() * TAU,
        );
        n.female = female;
        n.kid = role == "kid";
        n.side = side_sign;
        n.behavior = if role == "kid" {
            NpcBehavior::Play
        } else {
            NpcBehavior::Wander
        };
        if n.kid {
            n.anchor = Some(Anchor {
                x: pt.0,
                y: pt.1,
                r: 7.0 + rng.next_f32() * 5.0,
            });
        }
        let (v0, v1) = role_speed_range(role);
        n.v_walk = v0 + rng.next_f32() * (v1 - v0);
        n.run = role == "jogger";
        n.v_run = if n.run {
            n.v_walk
        } else {
            2.4 + rng.next_f32() * 1.0
        };
        n.wait = rng.next_f32() * 3.0;
        n.meet_cd = 6.0 + rng.next_f32() * 14.0;
        n.look_seed = look_seed;
        let line = AMBIENT_LINES
            [(rng.next_f32() * AMBIENT_LINES.len() as f32) as usize % AMBIENT_LINES.len()];
        n.chat = vec![vec![line.to_string()]];
        npcs.push(n);
        true
    }

    pub fn step(
        &mut self,
        dt: f32,
        player: &PlayerState,
        state: &GameState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        nav: &NavGraph,
        vehicles: &[Vehicle],
        npcs: &mut Vec<Npc>,
        rng: &mut Rng,
    ) {
        self.call_t -= dt;
        self.greet_t -= dt;

        // Manage spots & routines periodically
        self.routine_acc += dt;
        let day_start = state.time < self.last_time - 1.0;
        self.last_time = state.time;
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.25) } else { 0.0 };
        if day_start || self.routine_acc >= 0.4 {
            self.routine_acc = 0.0;
            self.update_spots(state, geo, npcs, rng);
            self.update_routines(state, geo, colliders, nav, npcs, day_start);
            self.maintain_ambient(state.time, player, geo, colliders, nav, npcs, rng);
        }

        self.spatial.rebuild(npcs);

        // Update speech bubbles & timers
        for n in npcs.iter_mut() {
            if n.speech_t > 0.0 {
                n.speech_t -= dt;
                if n.speech_t <= 0.0 {
                    n.speech_bubble = None;
                }
            }
            if n.grudge > 0.0 {
                n.grudge = (n.grudge - dt).max(0.0);
            }
            if n.greet_cd > 0.0 {
                n.greet_cd -= dt;
            }
            if n.bump_cd > 0.0 {
                n.bump_cd -= dt;
            }
            if n.flinch_t > 0.0 {
                n.flinch_t -= dt;
            }
        }

        // Greeting in passing
        if self.greet_t <= 0.0 {
            self.greet_t = 1.5;
            for n in npcs.iter_mut() {
                if n.dead || n.talking || n.greet_cd > 0.0 {
                    continue;
                }
                let d = (n.x - player.x).hypot(n.y - player.y);
                if d < 5.5 {
                    if let Some(g) = pass_greeting(state, n, rng) {
                        n.speech_bubble = Some(g);
                        n.speech_t = 2.4;
                        n.greet_cd = 25.0;
                        break;
                    }
                }
            }
        }

        // Per-NPC simulation
        let len = npcs.len();
        for i in 0..len {
            if npcs[i].dead {
                continue;
            }
            let d_player = (npcs[i].x - player.x).hypot(npcs[i].y - player.y);
            let cheap = d_player > 60.0;

            if npcs[i].talking {
                npcs[i].vx = 0.0;
                npcs[i].vy = 0.0;
                npcs[i].speed = 0.0;
                npcs[i].idle_state = NpcIdleState::Talk;
                let ang = (player.y - npcs[i].y).atan2(player.x - npcs[i].x);
                turn_to(&mut npcs[i], ang, 6.0, dt);
                continue;
            }

            let mut want_go = false;
            let mut want_x = npcs[i].x;
            let mut want_y = npcs[i].y;
            let mut want_v = npcs[i].v_walk;
            let mut want_arrive = false;
            let mut is_crossing = false;

            let behavior = npcs[i].behavior;
            match behavior {
                NpcBehavior::Wander => {
                    let is_ambient = npcs[i].kind == NpcKind::Ambient;
                    if is_ambient && npcs[i].meet_cd > 0.0 {
                        npcs[i].meet_cd = (npcs[i].meet_cd - dt).max(0.0);
                    }
                    if npcs[i].pause > 0.0 {
                        npcs[i].pause -= dt;
                        npcs[i].t1 -= dt;
                        if let Some(pi) = npcs[i].partner_idx {
                            if pi < npcs.len() && !npcs[pi].dead {
                                let pd = (npcs[pi].x - npcs[i].x).hypot(npcs[pi].y - npcs[i].y);
                                if pd < 3.8 {
                                    npcs[i].face_target = Some([npcs[pi].x, npcs[pi].y]);
                                } else {
                                    npcs[i].partner_idx = None;
                                }
                            } else {
                                npcs[i].partner_idx = None;
                            }
                        }
                        if npcs[i].t1 <= 0.0 {
                            npcs[i].t1 = 2.0 + rng.next_f32() * 2.5;
                            let roll = rng.next_f32();
                            npcs[i].idle_state = if npcs[i].partner_idx.is_some() {
                                if roll < 0.62 {
                                    NpcIdleState::Talk
                                } else if roll < 0.80 {
                                    NpcIdleState::Wave
                                } else {
                                    NpcIdleState::Idle
                                }
                            } else if roll < 0.35 {
                                NpcIdleState::Talk
                            } else if roll < 0.55 {
                                NpcIdleState::Wave
                            } else {
                                NpcIdleState::Idle
                            };
                        }
                        if npcs[i].pause <= 0.0 {
                            npcs[i].idle_state = NpcIdleState::Idle;
                            npcs[i].face_target = None;
                            npcs[i].partner_idx = None;
                            if is_ambient {
                                npcs[i].meet_cd = 18.0 + rng.next_f32() * 22.0;
                            }
                        }
                    } else if !npcs[i].path.is_empty() && npcs[i].path_idx < npcs[i].path.len() {
                        let (go, wx, wy, wv) =
                            follow_path(&mut npcs[i], dt, vehicles, &mut want_go);
                        if go {
                            is_crossing = npcs[i]
                                .path
                                .get(npcs[i].path_idx)
                                .is_some_and(|w| w.is_crossing);
                            let mut tx = wx;
                            let mut ty = wy;
                            if is_ambient && !is_crossing {
                                if let Some(fp) = footpath_shoulder_point(
                                    geo,
                                    colliders,
                                    tx,
                                    ty,
                                    npcs[i].side,
                                    npcs[i].look_seed,
                                ) {
                                    if (fp[0] - npcs[i].x).hypot(fp[1] - npcs[i].y) > 0.6 {
                                        tx = fp[0];
                                        ty = fp[1];
                                    }
                                }
                            }
                            let mut started_adda = false;
                            if is_ambient
                                && !cheap
                                && !is_crossing
                                && !npcs[i].run
                                && npcs[i].meet_cd <= 0.0
                                && on_main_asphalt(geo, npcs[i].x, npcs[i].y).is_none()
                            {
                                if let Some((hub, _)) = self.nearest_hub(npcs[i].x, npcs[i].y) {
                                    let p_pause = hub_pause_prob(hub.kind, state.time);
                                    if rng.next_f32() < p_pause * (dt * 0.65).min(0.45) {
                                        started_adda = self.start_bazaar_adda(
                                            i,
                                            hub,
                                            d_player,
                                            npcs,
                                            rng,
                                        );
                                    }
                                }
                            }
                            if !started_adda {
                                want_go = true;
                                want_x = tx;
                                want_y = ty;
                                want_v = wv;
                            }
                        } else if npcs[i].path_idx >= npcs[i].path.len() {
                            npcs[i].path.clear();
                            let mut started_adda = false;
                            if is_ambient
                                && !npcs[i].run
                                && npcs[i].meet_cd <= 0.0
                                && on_main_asphalt(geo, npcs[i].x, npcs[i].y).is_none()
                            {
                                if let Some((hub, _)) = self.nearest_hub(npcs[i].x, npcs[i].y) {
                                    if rng.next_f32() < hub_pause_prob(hub.kind, state.time) {
                                        started_adda = self.start_bazaar_adda(
                                            i,
                                            hub,
                                            d_player,
                                            npcs,
                                            rng,
                                        );
                                    }
                                }
                            }
                            if !started_adda {
                                npcs[i].wait = 1.5 + rng.next_f32() * 4.5;
                            }
                        }
                    } else if npcs[i].wait > 0.0 {
                        npcs[i].wait -= dt;
                    } else {
                        // Pick new destination on nav graph (hub-weighted for ambient pedestrians)
                        let hub_dest = if is_ambient && rng.next_f32() < 0.55 {
                            self.pick_weighted_hub(
                                npcs[i].x,
                                npcs[i].y,
                                25.0,
                                160.0,
                                state.time,
                                rng,
                            )
                            .and_then(|hub| {
                                let ang = rng.next_f32() * TAU;
                                let off = 1.5 + rng.next_f32() * (hub.r * 0.65);
                                nav.nearest_node(
                                    hub.x + ang.cos() * off,
                                    hub.y + ang.sin() * off,
                                    |_, _| true,
                                )
                                .map(|ni| (nav.nodes[ni].x, nav.nodes[ni].y))
                            })
                        } else {
                            None
                        };
                        let dest = hub_dest
                            .or_else(|| nav.random_point(rng, npcs[i].x, npcs[i].y, 35.0, 150.0).map(|(x, y, _)| (x, y)));
                        if let Some(dest) = dest {
                            if let Some(path) = nav.find_path(
                                &mut self.scratch,
                                npcs[i].x,
                                npcs[i].y,
                                dest.0,
                                dest.1,
                                Some(npcs[i].heading),
                                geo,
                                colliders,
                            ) {
                                npcs[i].path = path;
                                npcs[i].path_idx = 0;
                            } else {
                                npcs[i].wait = 2.0;
                            }
                        } else {
                            npcs[i].wait = 2.0;
                        }
                    }
                }
                NpcBehavior::Pace => {
                    if npcs[i].wait > 0.0 {
                        npcs[i].wait -= dt;
                    } else {
                        let a = npcs[i].anchor.unwrap_or(Anchor {
                            x: npcs[i].x,
                            y: npcs[i].y,
                            r: 3.0,
                        });
                        if !npcs[i].has_w
                            || (npcs[i].wp_x - npcs[i].x).hypot(npcs[i].wp_y - npcs[i].y) < 0.6
                        {
                            let ang = npcs[i].heading
                                + if rng.next_f32() < 0.5 { 0.0 } else { PI };
                            let d = (0.6 + rng.next_f32() * 0.4) * a.r;
                            let tx = a.x + ang.cos() * d;
                            let ty = a.y + ang.sin() * d;
                            if walkable(geo, colliders, tx, ty) {
                                npcs[i].wp_x = tx;
                                npcs[i].wp_y = ty;
                            } else {
                                npcs[i].wp_x = a.x;
                                npcs[i].wp_y = a.y;
                            }
                            npcs[i].has_w = true;
                            if rng.next_f32() < 0.6 {
                                npcs[i].wait = 1.5 + rng.next_f32() * 3.5;
                                npcs[i].has_w = false;
                            }
                        }
                        if npcs[i].wait <= 0.0 {
                            want_go = true;
                            want_x = npcs[i].wp_x;
                            want_y = npcs[i].wp_y;
                            want_v = npcs[i].v_walk.min(1.0);
                        }
                    }
                }
                NpcBehavior::Play => {
                    if npcs[i].wait > 0.0 {
                        npcs[i].wait -= dt;
                        if npcs[i].wait <= 0.0 {
                            npcs[i].idle_state = NpcIdleState::Idle;
                        }
                    } else {
                        let a = npcs[i].anchor.unwrap_or(Anchor {
                            x: npcs[i].x,
                            y: npcs[i].y,
                            r: 8.0,
                        });
                        if !npcs[i].has_w
                            || (npcs[i].wp_x - npcs[i].x).hypot(npcs[i].wp_y - npcs[i].y) < 0.8
                        {
                            for _ in 0..4 {
                                let ang = rng.next_f32() * TAU;
                                let d = 2.0 + rng.next_f32() * a.r;
                                let tx = a.x + ang.cos() * d;
                                let ty = a.y + ang.sin() * d;
                                if walkable(geo, colliders, tx, ty) {
                                    npcs[i].wp_x = tx;
                                    npcs[i].wp_y = ty;
                                    break;
                                }
                            }
                            npcs[i].has_w = true;
                            if rng.next_f32() < 0.45 {
                                npcs[i].wait = 0.6 + rng.next_f32() * 1.9;
                                npcs[i].idle_state = if rng.next_f32() < 0.5 {
                                    NpcIdleState::Wave
                                } else {
                                    NpcIdleState::Idle
                                };
                            }
                        }
                        if npcs[i].wait <= 0.0 {
                            want_go = true;
                            want_x = npcs[i].wp_x;
                            want_y = npcs[i].wp_y;
                            want_v = npcs[i].v_run;
                        }
                    }
                }
                NpcBehavior::Vendor => {
                    npcs[i].t1 -= dt;
                    if npcs[i].t1 <= 0.0 {
                        if npcs[i].idle_state == NpcIdleState::Talk {
                            npcs[i].idle_state = NpcIdleState::Idle;
                            npcs[i].t1 = 3.0 + rng.next_f32() * 5.0;
                            npcs[i].face_target = None;
                        } else if d_player < 14.0 && rng.next_f32() < 0.5 {
                            npcs[i].idle_state = if d_player < 9.0 && rng.next_f32() < 0.3 {
                                NpcIdleState::Wave
                            } else {
                                NpcIdleState::Talk
                            };
                            npcs[i].t1 = 2.0 + rng.next_f32() * 2.0;
                            npcs[i].face_target = Some([player.x, player.y]);
                        } else {
                            npcs[i].t1 = 2.0 + rng.next_f32() * 4.0;
                            npcs[i].face_target = None;
                        }
                        if d_player > 2.5
                            && d_player < 12.0
                            && self.call_t <= 0.0
                            && npcs[i].kind == NpcKind::Spot
                            && rng.next_f32() < 0.4
                        {
                            let line = VENDOR_CALLS
                                [(rng.next_f32() * VENDOR_CALLS.len() as f32) as usize
                                    % VENDOR_CALLS.len()];
                            npcs[i].speech_bubble = Some(line.to_string());
                            npcs[i].speech_t = 2.6;
                            self.call_t = 7.0 + rng.next_f32() * 7.0;
                        }
                    }
                }
                NpcBehavior::Dance => {
                    let a = npcs[i].anchor.unwrap_or(Anchor {
                        x: self.dance_pos[0],
                        y: self.dance_pos[1],
                        r: self.dance_r,
                    });
                    npcs[i].t1 += dt;
                    let beat = npcs[i].t1 % 2.4;
                    let ang = (npcs[i].y - a.y).atan2(npcs[i].x - a.x)
                        + if beat < 1.5 { 0.35 } else { 0.0 };
                    if beat < 1.5 {
                        want_go = true;
                        want_x = a.x + ang.cos() * a.r;
                        want_y = a.y + ang.sin() * a.r;
                        want_v = 0.75;
                    } else {
                        npcs[i].face_target = Some([
                            a.x + (ang + 1.2).cos() * a.r,
                            a.y + (ang + 1.2).sin() * a.r,
                        ]);
                    }
                    npcs[i].idle_state = NpcIdleState::Dance;
                }
                NpcBehavior::Chat => {
                    npcs[i].t1 -= dt;
                    if let Some(pi) = npcs[i].partner_idx {
                        if pi < npcs.len() && !npcs[pi].dead {
                            npcs[i].face_target = Some([npcs[pi].x, npcs[pi].y]);
                        }
                    }
                    if npcs[i].t1 <= 0.0 {
                        npcs[i].t1 = 2.5 + rng.next_f32() * 3.5;
                        npcs[i].idle_state = if npcs[i].idle_state == NpcIdleState::Talk {
                            NpcIdleState::Idle
                        } else {
                            NpcIdleState::Talk
                        };
                    }
                }
                NpcBehavior::Follow => {
                    let d = (npcs[i].x - player.x).hypot(npcs[i].y - player.y);
                    if d > 2.7 {
                        let inv = 1.0 / d.max(1e-4);
                        want_go = true;
                        want_x = player.x + (npcs[i].x - player.x) * inv * 2.0;
                        want_y = player.y + (npcs[i].y - player.y) * inv * 2.0;
                        want_v = if d > 10.0 {
                            npcs[i].v_run
                        } else {
                            (npcs[i].v_run * 0.6).min(0.9 + (d - 2.0) * 0.6)
                        };
                        want_arrive = true;
                    } else {
                        npcs[i].face_target = Some([player.x, player.y]);
                    }
                }
                NpcBehavior::Football | NpcBehavior::Sit | NpcBehavior::Idle | NpcBehavior::Companion | NpcBehavior::Patrol => {
                    // Football kids are stepped by quests::step_football_match
                    if behavior == NpcBehavior::Football && npcs[i].has_w {
                        want_go = true;
                        want_x = npcs[i].wp_x;
                        want_y = npcs[i].wp_y;
                        want_v = npcs[i].v_run;
                        want_arrive = true;
                    }
                }
            }

            locomote_npc(
                i,
                dt,
                cheap,
                want_go,
                want_x,
                want_y,
                want_v,
                want_arrive,
                is_crossing,
                player,
                vehicles,
                geo,
                colliders,
                &mut self.spatial,
                npcs,
            );

            if let Some(zf) = npcs[i].z_fix {
                if zf.is_finite() {
                    npcs[i].z = zf;
                }
            } else {
                let g = crate::world_helpers::walking_height(geo, colliders, npcs[i].x, npcs[i].y);
                if g.is_finite() {
                    if !npcs[i].z.is_finite() || (g - npcs[i].z).abs() >= 0.6 {
                        npcs[i].z = g;
                    } else {
                        npcs[i].z += (g - npcs[i].z) * (dt * 14.0).min(1.0);
                    }
                }
            }
        }
    }

    fn start_bazaar_adda(
        &mut self,
        idx: usize,
        hub: ActivityHub,
        d_player: f32,
        npcs: &mut [Npc],
        rng: &mut Rng,
    ) -> bool {
        let nx = npcs[idx].x;
        let ny = npcs[idx].y;
        self.spatial.query(nx, ny, 3.2, npcs);
        let mut paused_neighbors = 0usize;
        let mut chosen_partner: Option<usize> = None;
        for &oi in &self.spatial.query_buf {
            if oi == idx || npcs[oi].dead {
                continue;
            }
            if npcs[oi].kind == NpcKind::Ambient && npcs[oi].pause > 1.5 {
                paused_neighbors += 1;
                if chosen_partner.is_none() {
                    chosen_partner = Some(oi);
                }
            }
        }
        // Cap small adda groups at 3 people so footpaths stay passable
        if paused_neighbors >= 3 {
            return false;
        }
        let dur = 6.0 + rng.next_f32() * 8.0; // 6-14 seconds
        npcs[idx].pause = dur;
        npcs[idx].t1 = 2.0 + rng.next_f32() * 2.5;
        npcs[idx].partner_idx = chosen_partner;
        if let Some(pi) = chosen_partner {
            let px = npcs[pi].x;
            let py = npcs[pi].y;
            npcs[idx].face_target = Some([px, py]);
            npcs[idx].idle_state = if rng.next_f32() < 0.7 {
                NpcIdleState::Talk
            } else {
                NpcIdleState::Wave
            };
            if npcs[pi].partner_idx.is_none() {
                npcs[pi].partner_idx = Some(idx);
                npcs[pi].face_target = Some([nx, ny]);
            }
        } else {
            npcs[idx].face_target = Some([hub.x, hub.y]);
            npcs[idx].idle_state = match hub.kind {
                HubKind::TeaAdda => {
                    if rng.next_f32() < 0.55 {
                        NpcIdleState::Talk
                    } else {
                        NpcIdleState::Wave
                    }
                }
                HubKind::Bazaar => {
                    if rng.next_f32() < 0.45 {
                        NpcIdleState::Talk
                    } else {
                        NpcIdleState::Idle
                    }
                }
                HubKind::MorningWalk => {
                    if rng.next_f32() < 0.4 {
                        NpcIdleState::Wave
                    } else {
                        NpcIdleState::Idle
                    }
                }
            };
        }
        if d_player > 2.5
            && d_player < 12.0
            && self.call_t <= 0.0
            && rng.next_f32() < 0.35
        {
            let line = ADDA_LINES
                [(rng.next_f32() * ADDA_LINES.len() as f32) as usize % ADDA_LINES.len()];
            npcs[idx].speech_bubble = Some(line.to_string());
            npcs[idx].speech_t = 2.4;
            self.call_t = 8.0 + rng.next_f32() * 8.0;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn maintain_ambient(
        &mut self,
        hour: f32,
        player: &PlayerState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        nav: &NavGraph,
        npcs: &mut Vec<Npc>,
        rng: &mut Rng,
    ) {
        let mut live_amb = 0usize;
        for n in npcs.iter_mut() {
            if n.kind == NpcKind::Ambient && !n.dead {
                let d = (n.x - player.x).hypot(n.y - player.y);
                if d > 235.0 && !n.talking {
                    n.dead = true;
                } else {
                    live_amb += 1;
                }
            }
        }
        // Compact dead ambient NPCs only if there are many, or recycle in place
        let desired = (self.target_ambient as f32 * crowd_at(hour)).round() as usize;
        if live_amb < desired {
            let need = (desired - live_amb).min(6);
            for _ in 0..need {
                self.spawn_ambient(
                    geo,
                    colliders,
                    nav,
                    player.x,
                    player.y,
                    hour,
                    false,
                    npcs,
                    rng,
                );
            }
        }
        if npcs.iter().filter(|n| n.dead).count() > 32 {
            // Chat partners are stored as indices. Compaction shifts every later index.
            let mut next = 0;
            let remap: Vec<_> = npcs.iter().map(|n| {
                if n.dead {
                    None
                } else {
                    next += 1;
                    Some(next - 1)
                }
            }).collect();
            npcs.retain(|n| !n.dead);
            for n in npcs {
                for link in [&mut n.partner_idx, &mut n.comp_idx, &mut n.lead_idx] {
                    *link = link.and_then(|i| remap.get(i).copied().flatten());
                }
            }
        }
    }

    fn update_spots(
        &mut self,
        state: &GameState,
        geo: &GeoData,
        npcs: &mut Vec<Npc>,
        rng: &mut Rng,
    ) {
        let px = state.player_pos[0];
        let py = state.player_pos[1];
        let hour = state.time;
        let bihu_on = hour >= 16.5
            && (state
                .quests
                .get("rongali_bihu")
                .is_some_and(|q| q.status == QuestStatus::Done || q.step >= 3));

        for sp in &mut self.spots {
            let d = (sp.x - px).hypot(sp.y - py);
            let cond = match &sp.kind {
                SpotKind::BihuDancers => bihu_on,
                _ => true,
            };
            let open = hour >= sp.h0 && hour < sp.h1 && cond;
            if !sp.active && open && d < sp.r {
                sp.active = true;
                spawn_spot_npcs(sp, geo, npcs, rng);
            } else if sp.active && (!open || d > sp.r + 60.0) {
                let mut any_talking = false;
                for n in npcs.iter_mut() {
                    if n.spot_id == Some(sp.id) && !n.dead {
                        if n.talking {
                            any_talking = true;
                        } else {
                            n.dead = true;
                        }
                    }
                }
                if !any_talking {
                    sp.active = false;
                }
            }
        }
    }

    fn update_routines(
        &mut self,
        state: &GameState,
        geo: &GeoData,
        colliders: &ColliderGrid,
        nav: &NavGraph,
        npcs: &mut Vec<Npc>,
        day_start: bool,
    ) {
        let t = state.time;
        let px = state.player_pos[0];
        let py = state.player_pos[1];

        // Named schedules (Dadu, Anjali)
        for (id, legs) in [
            ("dadu", vec![(6.6_f32, self.bus_pos, NpcBehavior::Idle), (9.6, self.dadu_home, NpcBehavior::Sit), (14.5, self.namghar_pos, NpcBehavior::Sit)]),
            ("anjali", vec![(13.9, self.photo_pos, NpcBehavior::Pace)]),
        ] {
            let Some(npc) = npcs.iter_mut().find(|n| n.id == id && !n.dead) else {
                continue;
            };
            if npc.talking {
                continue;
            }
            let mut cur_idx = 0_u8;
            for (k, (at, _, _)) in legs.iter().enumerate() {
                if t >= *at {
                    // Dadu only goes to tea at 6.6 if morning_sah is done
                    if id == "dadu"
                        && k == 0
                        && !state
                            .quests
                            .get("morning_sah")
                            .is_some_and(|q| q.status == QuestStatus::Done)
                    {
                        continue;
                    }
                    cur_idx = (k + 1) as u8;
                }
            }
            let prev = self.named_sched_state.get(id).copied().unwrap_or(0);
            if prev != cur_idx || day_start {
                self.named_sched_state.insert(id.to_string(), cur_idx);
                let (dest, beh) = if cur_idx == 0 {
                    if id == "dadu" {
                        (self.dadu_home, NpcBehavior::Sit)
                    } else {
                        (self.anjali_home, NpcBehavior::Wander)
                    }
                } else {
                    let (_, pt, b) = legs[(cur_idx - 1) as usize];
                    (pt, b)
                };
                if day_start || ((npc.x - px).hypot(npc.y - py) > 90.0) {
                    npc.x = dest[0];
                    npc.y = dest[1];
                    npc.z = ground_at(geo, dest[0], dest[1]);
                    npc.behavior = beh;
                    npc.idle_state = if beh == NpcBehavior::Sit {
                        NpcIdleState::Sit
                    } else {
                        NpcIdleState::Idle
                    };
                }
            }
        }

        // Residents
        for r in &mut self.residents {
            if day_start {
                if let Some(ref aid) = r.active_npc_id {
                    if let Some(n) = npcs.iter_mut().find(|n| n.id == *aid) {
                        n.dead = true;
                    }
                }
                r.active_npc_id = None;
                r.active_leg = None;
            }
            if let Some(ref aid) = r.active_npc_id {
                if let Some(n) = npcs.iter_mut().find(|n| n.id == *aid && !n.dead) {
                    let d = (n.x - px).hypot(n.y - py);
                    if d > 230.0 && !n.talking {
                        n.dead = true;
                        r.active_npc_id = None;
                    }
                    continue;
                } else {
                    r.active_npc_id = None;
                }
            }
            // Spawn if virtual position is within 170m
            if let Some((vx, vy, leg_idx, stay_beh)) = virtual_at(r, t) {
                if (vx - px).hypot(vy - py) <= 170.0 {
                    let [sx, sy] = find_open(geo, colliders, vx, vy);
                    let z = ground_at(geo, sx, sy);
                    let mut n = Npc::new(
                        r.id.clone(),
                        r.name.clone(),
                        r.role.clone(),
                        r.title.clone(),
                        NpcKind::Resident,
                        sx,
                        sy,
                        z,
                        0.0,
                    );
                    n.female = r.female;
                    n.kid = r.role == "kid";
                    n.v_walk = r.speed;
                    n.behavior = stay_beh;
                    if stay_beh == NpcBehavior::Sit {
                        n.idle_state = NpcIdleState::Sit;
                    }
                    if stay_beh == NpcBehavior::Wander {
                        if let Some(leg) = r.legs.get(leg_idx) {
                            if let Some(path) = nav.find_path(
                                &mut self.scratch,
                                sx,
                                sy,
                                leg.to[0],
                                leg.to[1],
                                None,
                                geo,
                                colliders,
                            ) {
                                n.path = path;
                            }
                        }
                    }
                    n.chat = vec![vec![format!(
                        "Nomoskar! I live near here. Heading out for the day."
                    )]];
                    r.active_npc_id = Some(r.id.clone());
                    r.active_leg = Some(leg_idx);
                    npcs.push(n);
                }
            }
        }
    }
}

fn build_resident_legs(
    r: &ResidentPlan,
    idx: usize,
    day: u32,
    bus: [f32; 2],
    bus_face: [f32; 2],
    school: [f32; 2],
    namghar: [f32; 2],
    namghar_face: [f32; 2],
    shop: [f32; 2],
    tea: [f32; 2],
    _nav: &NavGraph,
) -> Vec<RoutineLeg> {
    let mut legs = Vec::new();
    let h = r.home;
    let s = |k: f32| rr(&r.id, 10.0 + k + day as f32 * 7.0);
    let mut from = h;
    let mut done = 0.0_f32;
    let mut push_leg = |arrive: f32,
                        to: [f32; 2],
                        mode: RoutineMode,
                        beh: NpcBehavior,
                        face: Option<[f32; 2]>,
                        floor: bool,
                        what: &'static str| {
        let d = (from[0] - to[0]).hypot(from[1] - to[1]);
        let dur = hrs(d, r.speed);
        let at = (arrive - dur).max(done);
        legs.push(RoutineLeg {
            at,
            to,
            mode,
            behavior: beh,
            face,
            floor,
            anchor: None,
            from_bus: false,
            pass: false,
            what,
        });
        from = to;
        done = at + dur;
    };

    match r.plan_kind {
        "commute" => {
            let arrive = 8.3 + s(1.0) * 0.6;
            let spot = [bus[0] + (idx as f32 - 2.0) * 1.4, bus[1]];
            push_leg(arrive, spot, RoutineMode::Stay, NpcBehavior::Idle, Some(bus_face), false, "bus");
            legs.push(RoutineLeg {
                at: done + 0.15,
                to: spot,
                mode: RoutineMode::Board,
                behavior: NpcBehavior::Idle,
                face: Some(bus_face),
                floor: false,
                anchor: None,
                from_bus: false,
                pass: false,
                what: "bus",
            });
            let back = 16.0 + s(2.0) * 0.7;
            legs.push(RoutineLeg {
                at: back,
                to: h,
                mode: RoutineMode::Gone,
                behavior: NpcBehavior::Wander,
                face: None,
                floor: false,
                anchor: None,
                from_bus: true,
                pass: false,
                what: "home",
            });
        }
        "school" | "kid" => {
            push_leg(7.8 + s(1.0) * 0.2, school, RoutineMode::Gone, NpcBehavior::Idle, None, false, "school");
            let out = (13.6 + s(2.0) * 0.4).max(done);
            legs.push(RoutineLeg {
                at: out,
                to: h,
                mode: RoutineMode::Gone,
                behavior: NpcBehavior::Wander,
                face: None,
                floor: false,
                anchor: None,
                from_bus: false,
                pass: false,
                what: "home",
            });
        }
        "market" => {
            push_leg(9.2 + s(2.0) * 0.8, shop, RoutineMode::Stay, NpcBehavior::Idle, None, false, "shop");
            push_leg(9.6 + s(2.0) * 0.8 + hrs((shop[0] - h[0]).hypot(shop[1] - h[1]), r.speed), h, RoutineMode::Gone, NpcBehavior::Idle, None, false, "home");
            push_leg(15.9 + s(3.0) * 0.4, tea, RoutineMode::Stay, NpcBehavior::Idle, None, false, "tea");
        }
        _ => {
            let mat = [namghar[0] + (idx as f32 - 13.0) * 0.95, namghar[1]];
            push_leg(16.1 + s(4.0) * 0.4, mat, RoutineMode::Stay, NpcBehavior::Sit, Some(namghar_face), true, "namghar");
        }
    }
    legs
}

fn virtual_at(r: &ResidentPlan, t: f32) -> Option<(f32, f32, usize, NpcBehavior)> {
    let mut k: Option<usize> = None;
    for (i, l) in r.legs.iter().enumerate() {
        if l.at <= t {
            k = Some(i);
        }
    }
    let k = k?;
    let leg = &r.legs[k];
    if leg.mode == RoutineMode::Board {
        if t < leg.at + 0.25 {
            return Some((leg.to[0], leg.to[1], k, NpcBehavior::Idle));
        }
        return None;
    }
    let origin = if k > 0 { r.legs[k - 1].to } else { r.home };
    let dur = hrs((origin[0] - leg.to[0]).hypot(origin[1] - leg.to[1]), r.speed);
    let f = if dur > 0.0 { (t - leg.at) / dur } else { 1.0 };
    if f < 1.0 {
        Some((
            origin[0] + (leg.to[0] - origin[0]) * f,
            origin[1] + (leg.to[1] - origin[1]) * f,
            k,
            NpcBehavior::Wander,
        ))
    } else if leg.mode == RoutineMode::Stay {
        Some((leg.to[0], leg.to[1], k, leg.behavior))
    } else {
        None
    }
}

fn spawn_spot_npcs(sp: &SpotDef, geo: &GeoData, npcs: &mut Vec<Npc>, rng: &mut Rng) {
    match &sp.kind {
        SpotKind::BihuDancers => {
            for k in 0..8 {
                let a = k as f32 / 8.0 * TAU;
                let woman = k % 2 == 0;
                let x = sp.x + a.cos() * 4.6;
                let y = sp.y + a.sin() * 4.6;
                let z = ground_at(geo, x, y);
                let mut n = Npc::new(
                    format!("spot_bihu_{}", k),
                    if woman { "Bihu Dancer" } else { "Dholia" },
                    if woman { "mekhela" } else { "commuter" },
                    "Bihu dancer",
                    NpcKind::Spot,
                    x,
                    y,
                    z,
                    a + PI * 0.5,
                );
                n.female = woman;
                n.behavior = NpcBehavior::Dance;
                n.idle_state = NpcIdleState::Dance;
                n.anchor = Some(Anchor {
                    x: sp.x,
                    y: sp.y,
                    r: 4.6,
                });
                n.spot_id = Some(sp.id);
                n.chat = vec![vec![if woman {
                    "Bihu-r xubhessa! Come, dance! It is only three steps, then you sway."
                } else {
                    "Hold the gamosa like this, and when the dhol goes fast, so do you!"
                }
                .to_string()]];
                npcs.push(n);
            }
        }
        SpotKind::HatigarhStall(k) => {
            let x = sp.x + 1.4;
            let y = sp.y;
            let z = ground_at(geo, x, y);
            let mut n = Npc::new(
                format!("spot_stall_{}", k),
                "Vendor",
                "vendor",
                "Stall vendor",
                NpcKind::Spot,
                x,
                y,
                z,
                PI,
            );
            n.behavior = NpcBehavior::Vendor;
            n.spot_id = Some(sp.id);
            npcs.push(n);
        }
        SpotKind::BusShelter => {
            for (idx, off) in [-0.6_f32, 0.6].iter().enumerate() {
                let x = sp.x + off;
                let y = sp.y;
                let z = ground_at(geo, x, y);
                let mut n = Npc::new(
                    format!("spot_bus_{}", idx),
                    if idx == 0 { "Commuter" } else { "Office Worker" },
                    if idx == 0 { "commuter" } else { "office" },
                    "Waiting for bus",
                    NpcKind::Spot,
                    x,
                    y,
                    z,
                    PI * 0.5,
                );
                n.behavior = NpcBehavior::Sit;
                n.idle_state = NpcIdleState::Sit;
                n.spot_id = Some(sp.id);
                npcs.push(n);
            }
        }
        SpotKind::ViewpointPair => {
            for (idx, off) in [-0.6_f32, 0.6].iter().enumerate() {
                let x = sp.x + off;
                let y = sp.y;
                let z = ground_at(geo, x, y);
                let mut n = Npc::new(
                    format!("spot_vp_{}", idx),
                    if idx == 0 { "Visitor" } else { "Local" },
                    if idx == 0 { "commuter" } else { "mekhela" },
                    "Visitor",
                    NpcKind::Spot,
                    x,
                    y,
                    z,
                    -PI * 0.5,
                );
                n.female = idx == 1;
                n.behavior = NpcBehavior::Chat;
                n.spot_id = Some(sp.id);
                npcs.push(n);
            }
        }
        SpotKind::ChatPair(roles) => {
            let a = rng.next_f32() * PI;
            let base_idx = npcs.len();
            for k in 0..2 {
                let sgn = if k == 1 { -1.0 } else { 1.0 };
                let x = sp.x + a.cos() * 0.55 * sgn;
                let y = sp.y + a.sin() * 0.55 * sgn;
                let z = ground_at(geo, x, y);
                let mut n = Npc::new(
                    format!("spot_chat_{}_{}", sp.id, k),
                    "Local",
                    roles[k],
                    "Local",
                    NpcKind::Spot,
                    x,
                    y,
                    z,
                    a + if k == 1 { 0.0 } else { PI },
                );
                n.behavior = NpcBehavior::Chat;
                n.partner_idx = Some(base_idx + (1 - k));
                n.spot_id = Some(sp.id);
                npcs.push(n);
            }
        }
        SpotKind::ParkKids => {
            for k in 0..2 {
                let x = sp.x + (rng.next_f32() - 0.5) * 8.0;
                let y = sp.y + (rng.next_f32() - 0.5) * 8.0;
                let z = ground_at(geo, x, y);
                let mut n = Npc::new(
                    format!("spot_pkid_{}", k),
                    "Kid",
                    "kid",
                    "Kid",
                    NpcKind::Spot,
                    x,
                    y,
                    z,
                    rng.next_f32() * TAU,
                );
                n.kid = true;
                n.behavior = NpcBehavior::Play;
                n.anchor = Some(Anchor {
                    x: sp.x,
                    y: sp.y,
                    r: 9.0,
                });
                n.spot_id = Some(sp.id);
                npcs.push(n);
            }
        }
        SpotKind::FootballMatch => {
            let fc = geo.field_center();
            for k in 0..6 {
                let team = if k < 3 { 0_u8 } else { 1_u8 };
                let j = (k % 3) as u8;
                let dir = if team == 0 { 1.0 } else { -1.0 };
                let x = fc.x - dir * (if j == 0 { 22.0 } else if j == 1 { 9.0 } else { 3.0 });
                let y = fc.y + (if j == 1 { -5.0 } else if j == 2 { 5.0 } else { 0.0 }) * dir;
                let z = ground_at(geo, x, y);
                let mut n = Npc::new(
                    format!("spot_fb_{}", k),
                    "Player",
                    "kid",
                    "Footballer",
                    NpcKind::Spot,
                    x,
                    y,
                    z,
                    if team == 0 { 0.0 } else { PI },
                );
                n.kid = true;
                n.behavior = NpcBehavior::Football;
                n.team = Some(team);
                n.fpos = j;
                n.fside = if j == 1 { -1.0 } else { 1.0 };
                n.v_run = 3.1;
                n.spot_id = Some(sp.id);
                npcs.push(n);
            }
        }
        SpotKind::Shopkeeper {
            shop_id,
            shop_title,
            greet,
            chat,
            heading,
            z,
            female,
        } => {
            let mut n = Npc::new(
                format!("spot_shop_{}", sp.id),
                shop_title.clone(),
                "vendor",
                shop_title.clone(),
                NpcKind::Spot,
                sp.x,
                sp.y,
                *z,
                *heading,
            );
            n.z_fix = Some(*z);
            n.female = *female;
            n.behavior = NpcBehavior::Vendor;
            n.shop = Some(shop_id.clone());
            n.shop_title = Some(shop_title.clone());
            n.greet = Some(greet.clone());
            n.chat = vec![vec![chat.clone()]];
            n.spot_id = Some(sp.id);
            npcs.push(n);
        }
    }
}

fn hub_time_weight(kind: HubKind, hour: f32) -> f32 {
    match kind {
        HubKind::MorningWalk => {
            if (5.5..=9.0).contains(&hour) {
                3.2
            } else if (16.5..=19.5).contains(&hour) {
                1.4
            } else {
                0.5
            }
        }
        HubKind::Bazaar => {
            if (10.0..=19.0).contains(&hour) {
                2.8
            } else if (19.0..=21.0).contains(&hour) || (8.0..10.0).contains(&hour) {
                1.5
            } else {
                0.55
            }
        }
        HubKind::TeaAdda => {
            if (17.0..=21.0).contains(&hour) {
                3.2
            } else if (5.5..=9.5).contains(&hour) {
                2.2
            } else {
                1.1
            }
        }
    }
}

fn hub_pause_prob(kind: HubKind, hour: f32) -> f32 {
    match kind {
        HubKind::MorningWalk => {
            if (5.5..=9.0).contains(&hour) {
                0.68
            } else {
                0.24
            }
        }
        HubKind::Bazaar => {
            if (10.0..=19.0).contains(&hour) {
                0.66
            } else if (19.0..=21.0).contains(&hour) {
                0.40
            } else {
                0.18
            }
        }
        HubKind::TeaAdda => {
            if (17.0..=21.0).contains(&hour) {
                0.76
            } else if (5.5..=9.5).contains(&hour) {
                0.55
            } else {
                0.35
            }
        }
    }
}

/// Returns `Some((road_center_y, half_width, signed_dy))` if `(x, y)` lies on Mother Teresa Rd asphalt.
fn on_main_asphalt(geo: &GeoData, x: f32, y: f32) -> Option<(f32, f32, f32)> {
    if geo.main_road.is_empty() {
        return None;
    }
    let min_x = geo.main_road.first().map(|p| p[0]).unwrap_or(-600.0);
    let max_x = geo.main_road.last().map(|p| p[0]).unwrap_or(600.0);
    if x < min_x - 2.0 || x > max_x + 2.0 {
        return None;
    }
    let (ry, half_w) = geo.main_road_at(x);
    let half_w = geet_world::roads::asph_half(geo, [x, ry, half_w * 2.0]);
    let dy = y - ry;
    if dy.abs() < half_w + 0.35 {
        Some((ry, half_w, dy))
    } else {
        None
    }
}

/// Projects a Mother Teresa Rd corridor point onto the walkable raised footpath shoulder.
fn footpath_shoulder_point(
    geo: &GeoData,
    colliders: &ColliderGrid,
    x: f32,
    y: f32,
    side_sign: f32,
    seed: u32,
) -> Option<[f32; 2]> {
    if geo.main_road.is_empty() {
        return None;
    }
    let min_x = geo.main_road.first().map(|p| p[0]).unwrap_or(-600.0);
    let max_x = geo.main_road.last().map(|p| p[0]).unwrap_or(600.0);
    if x < min_x - 2.0 || x > max_x + 2.0 {
        return None;
    }
    let (ry, half_w) = geo.main_road_at(x);
    let half_w = geet_world::roads::asph_half(geo, [x, ry, half_w * 2.0]);
    let dy = y - ry;
    if dy.abs() >= half_w + 2.8 {
        return None;
    }
    let pref_side = if side_sign >= 0.0 { 1.0 } else { -1.0 };
    let offset = half_w + 0.55 + (seed % 5) as f32 * 0.16;
    let p_pref = [x, ry + pref_side * offset];
    if walkable(geo, colliders, p_pref[0], p_pref[1]) {
        return Some(p_pref);
    }
    let p_alt = [x, ry - pref_side * offset];
    if walkable(geo, colliders, p_alt[0], p_alt[1]) {
        return Some(p_alt);
    }
    None
}

fn roll_role(hour: f32, rng: &mut Rng) -> &'static str {
    let early = (5.5..=9.0).contains(&hour);
    let am = (7.3..9.7).contains(&hour);
    let bazaar = (10.0..=19.0).contains(&hour);
    let evening_adda = (17.0..=21.0).contains(&hour);
    let pm = (13.8..16.8).contains(&hour);
    let school = am || pm;
    let weights = [
        ("commuter", 0.15 + if am || evening_adda { 0.10 } else { 0.0 }),
        ("shopper", 0.11 + if bazaar { 0.12 } else { 0.0 }),
        ("student", 0.06 + if school { 0.16 } else if evening_adda { 0.06 } else { 0.0 }),
        ("elder", 0.09 + if early || evening_adda { 0.08 } else { 0.0 }),
        ("jogger", if early { 0.20 } else { 0.025 }),
        ("kid", 0.07 + if pm { 0.05 } else { 0.0 }),
        ("mekhela", 0.10 + if bazaar { 0.05 } else { 0.0 }),
        ("sari", 0.07 + if bazaar { 0.04 } else { 0.0 }),
        ("office", 0.07 + if am { 0.07 } else { 0.0 }),
        ("phone", 0.07 + if evening_adda { 0.04 } else { 0.0 }),
    ];
    let total: f32 = weights.iter().map(|w| w.1).sum();
    let mut r = rng.next_f32() * total;
    for (role, w) in weights {
        r -= w;
        if r <= 0.0 {
            return role;
        }
    }
    "commuter"
}

fn role_speed_range(role: &str) -> (f32, f32) {
    match role {
        "commuter" | "office" => (1.25, 1.6),
        "shopper" | "mekhela" | "sari" => (1.0, 1.3),
        "student" => (1.1, 1.5),
        "elder" => (0.8, 1.0),
        "jogger" => (2.6, 3.2),
        "kid" => (1.0, 1.3),
        "phone" => (0.85, 1.1),
        _ => (1.1, 1.5),
    }
}

fn role_label(role: &str) -> &'static str {
    match role {
        "commuter" => "Commuter",
        "shopper" => "Shopper",
        "student" => "Student",
        "elder" => "Elder",
        "jogger" => "Jogger",
        "kid" => "Kid",
        "mekhela" | "sari" | "phone" => "Local",
        "office" => "Office worker",
        "vendor" => "Vendor",
        "priest" => "Priest",
        "guard" => "Guard",
        _ => "Local",
    }
}

fn crowd_at(h: f32) -> f32 {
    const CURVE: &[(f32, f32)] = &[
        (5.5, 0.58),
        (6.5, 0.76),
        (8.0, 0.96),
        (10.0, 1.00),
        (13.0, 0.74),
        (15.5, 0.92),
        (17.5, 1.00),
        (19.5, 0.88),
        (21.0, 0.58),
        (22.5, 0.32),
    ];
    if h <= CURVE[0].0 {
        return CURVE[0].1;
    }
    for i in 1..CURVE.len() {
        if h < CURVE[i].0 {
            let (h0, a) = CURVE[i - 1];
            let (h1, b) = CURVE[i];
            let t = ((h - h0) / (h1 - h0)).clamp(0.0, 1.0);
            return a + (b - a) * t;
        }
    }
    CURVE[CURVE.len() - 1].1
}

fn turn_to(n: &mut Npc, ang: f32, rate: f32, dt: f32) {
    let d = wrap_pi(ang - n.heading);
    let w = (d * rate * 0.8).clamp(-rate, rate);
    n.hv += (w - n.hv) * (1.0 - (-18.0 * dt).exp());
    n.heading = wrap_pi(n.heading + n.hv * dt);
}

pub fn gap_to_cross(n: &mut Npc, dt: f32, vehicles: &[Vehicle]) -> bool {
    n.kerb_t += dt;
    let need = if n.kerb_t > 12.0 {
        1.6
    } else if n.kerb_t > 6.0 {
        2.4
    } else {
        3.5
    };
    let mut ok = true;
    for v in vehicles {
        let dx = n.x - v.x;
        let dy = n.y - v.y;
        let d = dx.hypot(dy);
        if d > 45.0 {
            continue;
        }
        if d < v.hl + 1.5 {
            ok = false;
            break;
        }
        let close = (dx * v.cs + dy * v.sn) / d * v.speed;
        let off = (-dx * v.sn + dy * v.cs).abs();
        if close < 0.3 || off > 9.0 {
            continue;
        }
        let t = (d - v.hl) / close;
        if t < need {
            ok = false;
            break;
        }
    }
    ok
}

fn follow_path(
    n: &mut Npc,
    dt: f32,
    vehicles: &[Vehicle],
    _want_go: &mut bool,
) -> (bool, f32, f32, f32) {
    if n.path_idx >= n.path.len() {
        return (false, n.x, n.y, n.v_walk);
    }
    let mut w = n.path[n.path_idx];
    let mut d = (w.x - n.x).hypot(w.y - n.y);
    if d < 0.9 + n.speed * 0.15 {
        n.path_idx += 1;
        n.stuck = 0.0;
        if n.path_idx >= n.path.len() {
            return (false, n.x, n.y, n.v_walk);
        }
        w = n.path[n.path_idx];
        d = (w.x - n.x).hypot(w.y - n.y);
    }
    if w.is_crossing
        && n.path_idx > 0
        && !n.path[n.path_idx - 1].is_crossing
        && d < 3.0
        && !gap_to_cross(n, dt, vehicles)
    {
        return (false, n.x, n.y, n.v_walk);
    }
    n.kerb_t = 0.0;
    let base_v = if n.run { n.v_run } else { n.v_walk };
    let v = base_v * if w.is_crossing { 1.35 } else { 1.0 };
    if n.speed < 0.1 {
        n.stuck += dt;
        if n.stuck > 3.0 {
            if n.path_idx + 1 < n.path.len() {
                n.path_idx += 1;
            }
            n.stuck = 0.0;
        }
    } else {
        n.stuck = 0.0;
    }
    let same = n
        .last_wp
        .is_some_and(|p| (p[0] - w.x).abs() < 0.01 && (p[1] - w.y).abs() < 0.01);
    if d < n.best_d - 0.4 {
        n.best_d = d;
        n.last_wp = Some([w.x, w.y]);
        n.prog_t = 0.0;
        n.replans = 0;
    } else if !same {
        n.best_d = d;
        n.last_wp = Some([w.x, w.y]);
        n.prog_t = 0.0;
    } else {
        n.prog_t += dt;
        if n.prog_t > 5.0 {
            n.prog_t = 0.0;
            n.replans += 1;
            if n.replans >= 2 {
                n.path.clear();
                n.replans = 0;
            }
        }
    }
    (true, w.x, w.y, v)
}

#[allow(clippy::too_many_arguments)]
fn locomote_npc(
    idx: usize,
    dt: f32,
    cheap: bool,
    want_go: bool,
    want_x: f32,
    want_y: f32,
    want_v: f32,
    want_arrive: bool,
    is_crossing: bool,
    player: &PlayerState,
    vehicles: &[Vehicle],
    geo: &GeoData,
    colliders: &ColliderGrid,
    spatial: &mut NpcSpatialHash,
    npcs: &mut [Npc],
) {
    let mut tvx = 0.0_f32;
    let mut tvy = 0.0_f32;
    let mut slow = 1.0_f32;
    let nx_cur = npcs[idx].x;
    let ny_cur = npcs[idx].y;
    let is_ambient = npcs[idx].kind == NpcKind::Ambient;
    let pref_side = if npcs[idx].side >= 0.0 { 1.0 } else { -1.0 };

    if want_go {
        let dx = want_x - nx_cur;
        let dy = want_y - ny_cur;
        let d = dx.hypot(dy).max(1e-4);
        let mut v = want_v;
        if want_arrive {
            v = v.min(d * 1.6 + 0.2);
        }
        let mut ux = dx / d;
        let mut uy = dy / d;
        if npcs[idx].detour_t > 0.0 {
            npcs[idx].detour_t -= dt;
            let (s, c) = npcs[idx].detour.sin_cos();
            let rx = ux * c - uy * s;
            uy = ux * s + uy * c;
            ux = rx;
        }
        let mut ax = 0.0_f32;
        let mut ay = 0.0_f32;
        if !cheap {
            spatial.query(nx_cur, ny_cur, 2.7, npcs);
            for &oi in &spatial.query_buf {
                if oi == idx {
                    continue;
                }
                let o = &npcs[oi];
                let rx = o.x - nx_cur;
                let ry = o.y - ny_cur;
                let dd = rx.hypot(ry);
                if dd > 2.6 || dd < 1e-3 {
                    continue;
                }
                if dd < 1.0 {
                    let w = 1.0 - dd;
                    ax -= rx / dd * w * 1.8;
                    ay -= ry / dd * w * 1.8;
                }
                let ahead = (rx * ux + ry * uy) / dd;
                if ahead < 0.35 {
                    continue;
                }
                let side = rx * -uy + ry * ux;
                let oncoming = o.speed > 0.2 && (o.vx * ux + o.vy * uy) < 0.0;
                let k = (2.6 - dd) / 2.6 * ahead * if oncoming { 1.3 } else { 0.9 };
                let dir = if side.abs() < 0.25 || side <= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                ax += -uy * dir * k * 1.4;
                ay += ux * dir * k * 1.4;
                if dd < 1.2 && ahead > 0.8 && o.speed < 0.3 {
                    slow = slow.min(0.5);
                }
            }
            // Player personal-space avoidance (< 3.5m)
            let rx = player.x - nx_cur;
            let ry = player.y - ny_cur;
            let dd = rx.hypot(ry);
            let r_avoid = if npcs[idx].grudge > 0.0 { 4.5 } else { 3.5 };
            if !player.flying && dd < r_avoid && dd > 1e-3 {
                if dd < 1.8 {
                    let w = (1.8 - dd) / 1.8;
                    ax -= rx / dd * w * 2.2;
                    ay -= ry / dd * w * 2.2;
                }
                let ahead = (rx * ux + ry * uy) / dd;
                if ahead > 0.15 {
                    let side = rx * -uy + ry * ux;
                    let dir = if side > 0.0 { -1.0 } else { 1.0 };
                    let k = (r_avoid - dd) / r_avoid * ahead.max(0.35);
                    ax += -uy * dir * k * 2.1;
                    ay += ux * dir * k * 2.1;
                    if dd < 1.2 && ahead > 0.75 {
                        slow = slow.min(0.25);
                    }
                }
            }
            // Oncoming vehicle avoidance (< 6.5m)
            for vhc in vehicles {
                let dxv = nx_cur - vhc.x;
                let dyv = ny_cur - vhc.y;
                let ddv = dxv.hypot(dyv);
                let trigger = 6.5 + vhc.hl;
                if ddv > trigger || ddv < 1e-3 {
                    continue;
                }
                let along = dxv * vhc.cs + dyv * vhc.sn;
                let lat = -dxv * vhc.sn + dyv * vhc.cs;
                let oncoming = along > -vhc.hl - 0.8
                    && along < trigger
                    && lat.abs() < vhc.hw + 2.4
                    && vhc.speed > 0.3;
                if oncoming || ddv < vhc.hl + 1.8 {
                    let prox = ((trigger - ddv) / trigger).clamp(0.0, 1.0);
                    let esc_side = if lat.abs() > 0.2 {
                        lat.signum()
                    } else {
                        pref_side
                    };
                    // Step laterally away from vehicle centerline onto the footpath/shoulder
                    ax += -vhc.sn * esc_side * prox * 3.4;
                    ay += vhc.cs * esc_side * prox * 3.4;
                    if ddv < vhc.hl + 2.2 {
                        ax += (dxv / ddv) * prox * 1.8;
                        ay += (dyv / ddv) * prox * 1.8;
                    }
                    if along > 0.0 && lat.abs() < vhc.hw + 1.3 {
                        slow = slow.min(0.25);
                    }
                }
            }
            // Footpath-keep bias when walking along Mother Teresa Rd (not crossing)
            if is_ambient && !is_crossing {
                if let Some((_, half_w, dy_road)) = on_main_asphalt(geo, nx_cur, ny_cur) {
                    let depth = (half_w + 0.35 - dy_road.abs()).clamp(0.0, half_w + 0.35);
                    let push = (depth / (half_w + 0.35)).clamp(0.25, 1.0);
                    let out_dir = if dy_road.abs() > 0.4 {
                        dy_road.signum()
                    } else {
                        pref_side
                    };
                    ay += out_dir * push * 1.6;
                }
            }
        }
        tvx = ux * v * slow + ax;
        tvy = uy * v * slow + ay;
        let tv = tvx.hypot(tvy);
        let vmax = v.max(0.6) * 1.25;
        if tv > vmax {
            tvx *= vmax / tv;
            tvy *= vmax / tv;
        }
    } else if is_ambient && !cheap && !npcs[idx].talking {
        // Gentle evasive step-aside when paused/idle and a vehicle or player gets too close
        let mut ex = 0.0_f32;
        let mut ey = 0.0_f32;
        for vhc in vehicles {
            let dxv = nx_cur - vhc.x;
            let dyv = ny_cur - vhc.y;
            let ddv = dxv.hypot(dyv);
            let trigger = 5.5 + vhc.hl;
            if ddv > trigger || ddv < 1e-3 {
                continue;
            }
            let along = dxv * vhc.cs + dyv * vhc.sn;
            let lat = -dxv * vhc.sn + dyv * vhc.cs;
            if (along > -vhc.hl && along < trigger && lat.abs() < vhc.hw + 1.8 && vhc.speed > 0.3)
                || ddv < vhc.hl + 1.5
            {
                let prox = ((trigger - ddv) / trigger).clamp(0.0, 1.0);
                let esc_side = if lat.abs() > 0.2 { lat.signum() } else { pref_side };
                ex += -vhc.sn * esc_side * prox * 2.2;
                ey += vhc.cs * esc_side * prox * 2.2;
            }
        }
        let rx = player.x - nx_cur;
        let ry = player.y - ny_cur;
        let dd = rx.hypot(ry);
        if !player.flying && dd < 1.35 && dd > 1e-3 {
            let w = (1.35 - dd) / 1.35;
            ex -= (rx / dd) * w * 1.2;
            ey -= (ry / dd) * w * 1.2;
        }
        let ev = ex.hypot(ey);
        if ev > 0.1 {
            let vmax = npcs[idx].v_walk.max(0.8);
            if ev > vmax {
                ex *= vmax / ev;
                ey *= vmax / ev;
            }
            tvx = ex;
            tvy = ey;
        }
    }

    if !tvx.is_finite() || !tvy.is_finite() {
        tvx = 0.0;
        tvy = 0.0;
    }

    let n = &mut npcs[idx];
    if !n.vx.is_finite() || !n.vy.is_finite() {
        n.vx = 0.0;
        n.vy = 0.0;
    }
    if !n.heading.is_finite() {
        n.heading = 0.0;
    }
    if !n.hv.is_finite() {
        n.hv = 0.0;
    }
    let k = (dt * 5.0).min(1.0);
    n.vx += (tvx - n.vx) * k;
    n.vy += (tvy - n.vy) * k;
    let mut sp = n.vx.hypot(n.vy);
    if !sp.is_finite() {
        n.vx = 0.0;
        n.vy = 0.0;
        sp = 0.0;
    }
    if sp > 0.04 {
        let mut nx = n.x + n.vx * dt;
        let mut ny = n.y + n.vy * dt;
        if !nx.is_finite() || !ny.is_finite() {
            nx = n.x;
            ny = n.y;
            n.vx = 0.0;
            n.vy = 0.0;
        } else if !walkable(geo, colliders, nx, ny) {
            let mut ok = false;
            if nx != n.x && walkable(geo, colliders, nx, n.y) {
                ny = n.y;
                ok = true;
            } else if ny != n.y && walkable(geo, colliders, n.x, ny) {
                nx = n.x;
                ok = true;
            } else {
                for a in [0.6_f32, -0.6, 1.2, -1.2] {
                    let (s, c) = a.sin_cos();
                    let qx = n.x + (n.vx * c - n.vy * s) * dt;
                    let qy = n.y + (n.vx * s + n.vy * c) * dt;
                    if walkable(geo, colliders, qx, qy) {
                        nx = qx;
                        ny = qy;
                        ok = true;
                        break;
                    }
                }
            }
            if !ok {
                nx = n.x;
                ny = n.y;
            }
        }
        let moved = (nx - n.x).hypot(ny - n.y);
        if dt > 0.0 {
            n.vx = (nx - n.x) / dt;
            n.vy = (ny - n.y) / dt;
        }
        n.gait_phase = (n.gait_phase + moved * 4.2) % std::f32::consts::TAU;
        n.x = nx;
        n.y = ny;
        sp = moved / dt.max(1e-4);
        if sp > 0.15 {
            let ang = n.vy.atan2(n.vx);
            if ang.is_finite() {
                turn_to(n, ang, 7.0, dt);
            }
        }
    } else {
        sp = 0.0;
    }
    n.speed = if sp.is_finite() { sp } else { 0.0 };
    if n.speed > 0.15 {
        n.idle_state = if n.speed > 1.9 && (n.run || n.speed > 2.2) {
            NpcIdleState::Run
        } else {
            NpcIdleState::Walk
        };
    } else if let Some(ft) = n.face_target {
        let ang = (ft[1] - n.y).atan2(ft[0] - n.x);
        if ang.is_finite() {
            turn_to(n, ang, 4.0, dt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traffic::VehicleKind;

    #[test]
    fn crowd_density_and_time_of_day_hub_weighting() {
        assert_eq!(ambient_target_for_quality(QualityPreset::Low), 42);
        assert_eq!(ambient_target_for_quality(QualityPreset::Medium), 80);
        assert_eq!(ambient_target_for_quality(QualityPreset::High), 136);

        // Morning walk (05:30-09:00) prioritizes MorningWalk hubs
        assert!(hub_time_weight(HubKind::MorningWalk, 6.5) > hub_time_weight(HubKind::Bazaar, 6.5));
        assert!(hub_pause_prob(HubKind::MorningWalk, 7.0) > hub_pause_prob(HubKind::Bazaar, 7.0));

        // Busy bazaar (10:00-19:00) prioritizes Bazaar hubs
        assert!(hub_time_weight(HubKind::Bazaar, 13.5) > hub_time_weight(HubKind::MorningWalk, 13.5));
        assert!(hub_pause_prob(HubKind::Bazaar, 14.0) > hub_pause_prob(HubKind::MorningWalk, 14.0));

        // Evening adda (17:00-21:00) prioritizes TeaAdda hubs
        assert!(hub_time_weight(HubKind::TeaAdda, 19.0) > hub_time_weight(HubKind::MorningWalk, 19.0));
        assert!(hub_pause_prob(HubKind::TeaAdda, 19.5) > hub_pause_prob(HubKind::Bazaar, 19.5));

        // Active ambient counts stay lively across the day
        for hour in [6.5_f32, 9.5, 13.0, 17.5, 19.5] {
            let low = (ambient_target_for_quality(QualityPreset::Low) as f32 * crowd_at(hour)).round() as usize;
            let med = (ambient_target_for_quality(QualityPreset::Medium) as f32 * crowd_at(hour)).round() as usize;
            let high = (ambient_target_for_quality(QualityPreset::High) as f32 * crowd_at(hour)).round() as usize;
            assert!(low >= 28 && low <= 42, "low={low} at {hour}");
            assert!(med >= 55 && med <= 80, "med={med} at {hour}");
            assert!(high >= 85 && high <= 136, "high={high} at {hour}");
        }
    }

    #[test]
    fn ambient_footpath_adda_and_vehicle_avoidance_stay_finite() {
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo = GeoData::load_from_dir(&data_dir).expect("load Geetanagar dataset");
        let world = geet_world::BuiltWorld::build(&geo, QualityPreset::Low);
        let nav = NavGraph::build(&geo, &world.colliders);
        let mut rng = Rng::new(42);
        let (mut npcs, mut mgr) = NpcManager::spawn_all(&geo, &world.colliders, &nav, QualityPreset::Medium, &mut rng);

        let named_count = npcs.iter().filter(|n| n.kind == NpcKind::Named).count();
        let ambient_count = npcs.iter().filter(|n| n.kind == NpcKind::Ambient).count();
        assert_eq!(named_count, 18);
        assert_eq!(ambient_count, 80);

        // Verify footpath projection onto Mother Teresa Rd shoulder is walkable and off asphalt
        let (ry, half_w) = geo.main_road_at(10.0);
        if let Some(fp) = footpath_shoulder_point(&geo, &world.colliders, 10.0, ry, 1.0, 2) {
            assert!(on_main_asphalt(&geo, fp[0], fp[1]).is_none());
            assert!(walkable(&geo, &world.colliders, fp[0], fp[1]));
        }

        // Verify oncoming vehicle avoidance steers an ambient pedestrian laterally
        let mut player = PlayerState::default();
        player.x = 200.0;
        player.y = 200.0;
        let test_idx = npcs.iter().position(|n| n.kind == NpcKind::Ambient).unwrap();
        let start_pt = find_open(&geo, &world.colliders, -20.0, ry + half_w + 1.1);
        npcs[test_idx].x = start_pt[0];
        npcs[test_idx].y = start_pt[1];
        npcs[test_idx].z = ground_at(&geo, start_pt[0], start_pt[1]);
        npcs[test_idx].vx = 0.0;
        npcs[test_idx].vy = 0.0;
        npcs[test_idx].side = 1.0;

        let oncoming_vehicle = Vehicle {
            kind: VehicleKind::Auto,
            route_idx: 0,
            dir: 1.0,
            s: 0.0,
            seg_i: 0,
            lat: 0.0,
            lane: 0,
            lat_off: 0.0,
            speed: 6.0,
            vmax: 7.0,
            acc: 1.6,
            x: start_pt[0] - 4.0,
            y: start_pt[1] - 0.5,
            z: npcs[test_idx].z,
            heading: 0.0,
            cs: 1.0,
            sn: 0.0,
            tx: 1.0,
            ty: 0.0,
            hl: 1.3,
            hw: 0.65,
            color_idx: 0,
            phase: 0.0,
            wob: 0.0,
            hold: 0.0,
            honk_cd: 0.0,
            brake: 0.0,
            lane_cd: 0.0,
            per_t: 0.0,
            obs_gap: 10.0,
            turn_t: 0.0,
            dh: 0.0,
            dwell: 0.0,
            stop_cd: 0.0,
        };
        let mut state = GameState::new_with_look(1);
        state.time = 18.0; // Evening adda + bazaar window
        state.player_pos = [start_pt[0] + 15.0, start_pt[1] + 15.0, 0.0];
        player.x = state.player_pos[0];
        player.y = state.player_pos[1];

        // Trigger a bazaar/adda pause and verify 6-14s range
        let hub = mgr.hubs[0];
        assert!(mgr.start_bazaar_adda(test_idx, hub, 10.0, &mut npcs, &mut rng));
        assert!((6.0..=14.0).contains(&npcs[test_idx].pause));

        // Step simulation with oncoming vehicle and verify every NPC stays finite and grounded
        let vehicles = [oncoming_vehicle];
        for _ in 0..30 {
            mgr.step(0.05, &player, &state, &geo, &world.colliders, &nav, &vehicles, &mut npcs, &mut rng);
        }
        for n in &npcs {
            assert!(n.x.is_finite() && n.y.is_finite() && n.z.is_finite(), "non-finite pos on {}", n.id);
            assert!(n.vx.is_finite() && n.vy.is_finite() && n.speed.is_finite(), "non-finite vel on {}", n.id);
            assert!(n.heading.is_finite() && n.hv.is_finite(), "non-finite heading on {}", n.id);
            let g = ground_at(&geo, n.x, n.y);
            if n.z_fix.is_none() {
                assert!((n.z - g).abs() < 1.5, "ungrounded NPC {}: z={} g={}", n.id, n.z, g);
            }
        }
    }
}
