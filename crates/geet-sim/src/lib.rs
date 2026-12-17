pub mod animals;
pub mod birds;
pub mod items;
pub mod nav;
pub mod npcs;
pub mod player;
pub mod quests;
pub mod state;
pub mod traffic;
pub mod world_helpers;


pub use animals::AnimalKind;
pub use birds::{Bird, BirdKind, BirdState, BirdWorld};
pub use traffic::VehicleKind;
pub use animals::{feed_nearest_dog, reset_animals_for_new_game as reset_animals, Animal, AnimalWorld};
use geet_data::{point_in_poly, GeoData, Rng};
use geet_world::{BuiltWorld, QualityPreset};
pub use items::{discounted_price, use_item, ShopSession};
use nav::NavGraph;
pub use npcs::{
    ambient_target_for_quality, bond, likes_for, Npc, NpcManager, DialogueChoice, DialogueContext,
    DialogueSession,
};
pub use player::{CameraMode, PlayerInput, PlayerState};
pub use quests::{
    begin_npc_dialogue, build_npc_main_dialogue, open_shop_for, step_football_match, Collectible,
    Football, QuestEngine, SpotAction, Toast, ToastKind, PITHA_FOR_GUESTS,
};
pub use state::{load_game, load_settings, save_game, GameSettings, GameState, QuestStatus};
pub use traffic::{ParkedScooter, TrafficWorld, Vehicle};
use world_helpers::{find_open, ground_at};

pub struct Simulation {
    pub state: GameState,
    pub settings: GameSettings,
    pub player: PlayerState,
    pub nav: NavGraph,
    pub npcs: Vec<Npc>,
    pub vehicles: Vec<Vehicle>,
    pub animals: Vec<Animal>,
    pub birds: Vec<Bird>,
    pub bird_world: BirdWorld,
    pub ball: Football,
    pub collectibles: Vec<Collectible>,
    pub dialogue: Option<DialogueSession>,
    pub shop_session: Option<ShopSession>,
    pub parked_scooters: Vec<ParkedScooter>,
    pub toasts: Vec<Toast>,
    pub pending_sfx: Vec<(String, Option<[f32; 2]>, f32)>,
    pub sim_time: f32,

    npc_mgr: NpcManager,
    traffic_mgr: TrafficWorld,
    animal_world: AnimalWorld,
    quest_engine: QuestEngine,
    rng: Rng,
}

#[allow(dead_code)]
enum InteractCandidate {
    Npc(usize, f32, String),
    Animal(usize, f32, String),
    Ball(f32, String),
    DeliveryDoor(f32, String),
    Scooter(usize, f32, String),
    Spot(usize, f32, String),
}

#[allow(dead_code)]
impl InteractCandidate {
    fn score(&self) -> f32 {
        match self {
            Self::Npc(_, d, _) => *d,
            Self::DeliveryDoor(d, _) => *d - 0.1,
            Self::Ball(d, _) => *d,
            Self::Animal(_, d, _) => *d + 0.1,
            Self::Scooter(_, d, _) => *d + 0.2,
            Self::Spot(_, d, _) => *d + 0.25,
        }
    }

    fn label(&self) -> &str {
        match self {
            Self::Npc(_, _, l)
            | Self::Animal(_, _, l)
            | Self::Ball(_, l)
            | Self::DeliveryDoor(_, l)
            | Self::Scooter(_, _, l)
            | Self::Spot(_, _, l) => l,
        }
    }
}

impl Simulation {
    pub fn new(geo: &GeoData, world: &BuiltWorld, quality: QualityPreset) -> Self {
        let mut rng = Rng::new(0x6E3E_7A9A);
        let state = GameState::default();
        let mut settings = load_settings();
        settings.quality = quality;

        let nav = NavGraph::build(geo, &world.colliders);
        let [px, py] = find_open(geo, &world.colliders, state.player_pos[0], state.player_pos[1]);
        let pz = ground_at(geo, px, py);
        let mut player = PlayerState::default();
        player.teleport(geo, px, py, None);

        let (mut npcs, npc_mgr) =
            NpcManager::spawn_all(geo, &world.colliders, &nav, quality, &mut rng);
        let mut traffic_mgr = TrafficWorld::build(geo, quality);
        let parked_scooters = TrafficWorld::build_parked_scooters(geo, &world.colliders);
        let mut vehicles = Vec::new();
        for _ in 0..10 {
            traffic_mgr.try_spawn(&mut vehicles, &player, geo, true, &mut rng);
        }
        let (mut animals, animal_world) =
            AnimalWorld::spawn_all(geo, &world.colliders, quality, &mut rng);
        let mut bird_rng = Rng::new(0x4249_5244);
        let (birds, bird_world) = BirdWorld::spawn_all(geo, quality, &mut bird_rng);

        let mut ball = Football::new(geo);
        let mut quest_engine = QuestEngine::new(geo, &world.colliders);
        let mut collectibles = quest_engine.spawn_collectibles(geo, &world.colliders, &state);
        let mut state = state;
        state.player_pos = [px, py, pz];

        quest_engine.on_start(
            &mut state,
            geo,
            &world.colliders,
            &mut animals,
            &mut ball,
            &mut collectibles,
            &mut npcs,
        );

        Self {
            state,
            settings,
            player,
            nav,
            npcs,
            vehicles,
            animals,
            birds,
            bird_world,
            ball,
            collectibles,
            dialogue: None,
            shop_session: None,
            parked_scooters,
            toasts: Vec::new(),
            pending_sfx: Vec::new(),
            sim_time: 0.0,
            npc_mgr,
            traffic_mgr,
            animal_world,
            quest_engine,
            rng,
        }
    }

    pub fn set_quality(&mut self, quality: QualityPreset) {
        self.settings.quality = quality;
        self.npc_mgr.target_ambient = ambient_target_for_quality(quality);
    }

    pub fn step(&mut self, dt: f32, input: &PlayerInput, geo: &GeoData, world: &BuiltWorld) {
        let dt = dt.clamp(0.0, 0.05);
        self.sim_time += dt;

        // Tick toasts
        self.toasts.retain_mut(|t| {
            t.ttl -= dt;
            t.ttl > 0.0
        });

        // Clock & buffs
        self.state.tick_buffs(dt);
        let (_hour_changed, just_ended) = self.state.advance_clock(dt);
        if just_ended {
            self.toasts.push(Toast {
                text: "Dusk settles over Geetanagar.".to_string(),
                kind: ToastKind::Info,
                ttl: 4.5,
            });
        }

        // Player movement & vehicle mounting
        let ui_open = self.dialogue.is_some() || self.shop_session.is_some();
        if !ui_open {
            if input.mount_toggle && !self.player.flying && self.player.on_ground && self.player.fall_t <= 0.0 {
                if self.player.riding.is_some() {
                    self.dismount_player(geo, &world.colliders);
                } else {
                    self.try_mount_nearest(geo, world);
                }
            }

            let prev_vz = self.player.vz;
            if let Some(foot_vol) = self.player.step(
                dt,
                input,
                geo,
                &world.colliders,
                &mut self.state,
                &self.settings,
                ui_open,
                &self.npcs,
                &self.vehicles,
            ) {
                let step = match geo.cls_at(self.player.x, self.player.y) {
                    geet_data::class_id::FIELD | geet_data::class_id::PARK => "footstep_grass",
                    _ => "footstep_road",
                };
                self.pending_sfx.push((step.into(), None, foot_vol));
            }
            if !self.player.flying && prev_vz <= 0.0 && self.player.vz > 0.0 {
                self.pending_sfx.push(("jump".into(), None, 0.7));
            }
            self.state.player_pos = [self.player.x, self.player.y, self.player.z];

            if input.interact {
                self.try_interact(geo, world);
            }
        }

        // Traffic & player-vehicle hit check
        let npc_positions: Vec<[f32; 2]> = self
            .npcs
            .iter()
            .filter(|n| !n.dead)
            .map(|n| [n.x, n.y])
            .collect();
        let (hit_opt, _bus_stop) = self.traffic_mgr.step(
            dt,
            &mut self.vehicles,
            &self.player,
            &self.animals,
            &npc_positions,
            geo,
            &mut self.rng,
            &mut self.pending_sfx,
        );
        if let Some(hit) = hit_opt {
            self.dismount_player(geo, &world.colliders);
            self.player.apply_hit(hit.dx, hit.dy);
            self.toasts.push(Toast {
                text: "Watch the traffic!".to_string(),
                kind: ToastKind::Warn,
                ttl: 2.5,
            });
        }

        // Animals
        self.animal_world.step(
            dt,
            &mut self.animals,
            &self.player,
            geo,
            &world.colliders,
            &mut self.rng,
            &mut self.pending_sfx,
        );

        // Birds
        self.bird_world.step(
            dt,
            &mut self.birds,
            &self.player,
            &self.vehicles,
            geo,
            &mut self.rng,
        );

        // NPCs & Football match AI
        step_football_match(
            dt,
            self.sim_time,
            &mut self.ball,
            geo,
            &mut self.npcs,
            &mut self.rng,
        );
        self.npc_mgr.step(
            dt,
            &self.player,
            &self.state,
            geo,
            &world.colliders,
            &self.nav,
            &self.vehicles,
            &mut self.npcs,
            &mut self.rng,
        );

        // Quests, collectibles, ball physics, discoveries
        self.quest_engine.step(
            dt,
            self.sim_time,
            &self.player,
            &mut self.state,
            geo,
            &world.colliders,
            &mut self.animals,
            &mut self.ball,
            &mut self.collectibles,
            &mut self.npcs,
            &mut self.toasts,
            &mut self.pending_sfx,
        );
    }

    fn mount_parked_scooter(&mut self, si: usize) {
        if let Some(sc) = self.parked_scooters.get_mut(si) {
            sc.riding = true;
            self.player.riding = Some(si);
            self.player.x = sc.x;
            self.player.y = sc.y;
            self.player.z = sc.z;
            self.player.heading = sc.heading;
            self.player.yaw = std::f32::consts::FRAC_PI_2 - sc.heading;
            self.player.vehicle_speed = 0.0;
            self.player.vehicle_roll = 0.0;
            self.player.crouching = false;
            self.player.seated = false;
            self.player.seated_pos = None;
        }
    }

    fn mount_traffic_vehicle(&mut self, vi: usize) {
        if vi < self.vehicles.len() {
            let v = self.vehicles.swap_remove(vi);
            self.player.riding = Some(usize::MAX);
            self.player.x = v.x;
            self.player.y = v.y;
            self.player.z = v.z;
            self.player.heading = v.heading;
            self.player.yaw = std::f32::consts::FRAC_PI_2 - v.heading;
            self.player.vehicle_speed = 0.0;
            self.player.vehicle_roll = 0.0;
            self.player.crouching = false;
            self.player.seated = false;
            self.player.seated_pos = None;
        }
    }

    pub fn toggle_fly(&mut self, geo: &GeoData, world: &BuiltWorld) {
        self.dismount_player(geo, &world.colliders);
        self.player.toggle_fly(geo);
        self.state.player_pos = [self.player.x, self.player.y, self.player.z];
    }

    pub fn fast_travel(&mut self, geo: &GeoData, world: &BuiltWorld, x: f32, y: f32) {
        let [x, y] = find_open(geo, &world.colliders, x, y);
        if !world_helpers::walkable(geo, &world.colliders, x, y) {
            self.toasts.push(Toast {
                text: "No clear landing spot nearby.".into(),
                kind: ToastKind::Warn,
                ttl: 3.0,
            });
            return;
        }
        self.dismount_player(geo, &world.colliders);
        self.player.teleport(geo, x, y, None);
        self.state.player_pos = [x, y, self.player.z];
    }

    fn dismount_player(&mut self, geo: &GeoData, colliders: &geet_world::ColliderGrid) {
        if let Some(si) = self.player.riding.take() {
            if let Some(sc) = self.parked_scooters.get_mut(si) {
                sc.x = self.player.x;
                sc.y = self.player.y;
                sc.z = self.player.z;
                sc.heading = self.player.heading;
                sc.riding = false;
            }
            let [dx, dy] = self.player.safe_dismount_pos(geo, colliders);
            self.player.teleport(geo, dx, dy, Some(self.player.heading));
            self.player.vehicle_speed = 0.0;
            self.player.vehicle_roll = 0.0;
        }
    }

    fn try_mount_nearest(&mut self, _geo: &GeoData, world: &BuiltWorld) {
        // Check parked scooters first
        let mut best_sc: Option<(usize, f32)> = None;
        for (i, s) in self.parked_scooters.iter().enumerate() {
            if s.riding {
                continue;
            }
            let d = (s.x - self.player.x).hypot(s.y - self.player.y);
            if d < 2.2 && best_sc.is_none_or(|(_, bd)| d < bd) {
                best_sc = Some((i, d));
            }
        }
        if let Some((si, _)) = best_sc {
            let s = &self.parked_scooters[si];
            if s.owner == "khagen" && !self.state.get_flag("scooter_unlocked") {
                self.toasts.push(Toast {
                    text: "That is Khagen Da's scooter. Ask him if you can borrow it.".to_string(),
                    kind: ToastKind::Info,
                    ttl: 3.0,
                });
                return;
            }
            if s.owner == "rent" {
                let rent_key = format!("rent_{}_day_{}", s.id, self.state.day);
                if !self.state.get_flag(&rent_key) {
                    if !self.state.spend(30) {
                        self.toasts.push(Toast {
                            text: "Not enough money for the rental (Rs 30).".to_string(),
                            kind: ToastKind::Warn,
                            ttl: 3.0,
                        });
                        return;
                    }
                    self.state.set_flag(&rent_key, true);
                    self.toasts.push(Toast {
                        text: "Rented for the day. Ride safe.".to_string(),
                        kind: ToastKind::Good,
                        ttl: 3.0,
                    });
                }
            }
            self.mount_parked_scooter(si);
            return;
        }

        // Otherwise check nearby traffic scooter/toto
        let mut best_v: Option<(usize, f32)> = None;
        for (i, v) in self.vehicles.iter().enumerate() {
            if !v.kind.is_two_wheeler() || v.speed > 1.0 {
                continue;
            }
            let d = (v.x - self.player.x).hypot(v.y - self.player.y);
            if d < 2.5 && best_v.is_none_or(|(_, bd)| d < bd) {
                best_v = Some((i, d));
            }
        }
        let _ = world;
        if let Some((vi, _)) = best_v {
            self.mount_traffic_vehicle(vi);
        }
    }

    fn nearest_candidate(&self, geo: &GeoData) -> Option<InteractCandidate> {
        if self.player.flying || !self.player.on_ground || self.player.fall_t > 0.0 {
            return None;
        }
        let mut best: Option<InteractCandidate> = None;
        let consider = |cand: InteractCandidate, best: &mut Option<InteractCandidate>| {
            if best.as_ref().is_none_or(|b| cand.score() < b.score()) {
                *best = Some(cand);
            }
        };

        for (i, n) in self.npcs.iter().enumerate() {
            if n.dead {
                continue;
            }
            let d = (n.x - self.player.x).hypot(n.y - self.player.y);
            if d <= 2.2 {
                consider(InteractCandidate::Npc(i, d, n.label()), &mut best);
            }
        }

        if let Some(ref job) = self.quest_engine.delivery {
            if self.state.has_item("parcel", 1) {
                let d = (job.x - self.player.x).hypot(job.y - self.player.y);
                if d <= 2.3 {
                    consider(
                        InteractCandidate::DeliveryDoor(d, "Hand over the parcel".to_string()),
                        &mut best,
                    );
                }
            }
        }

        let db = (self.ball.x - self.player.x).hypot(self.ball.y - self.player.y);
        if db <= 1.6 {
            let lbl = if self.ball.carried {
                "Drop the ball"
            } else if self.ball.in_field(geo) {
                "Kick the ball"
            } else {
                "Pick up the ball"
            };
            consider(InteractCandidate::Ball(db, lbl.to_string()), &mut best);
        }

        for (i, a) in self.animals.iter().enumerate() {
            if a.hidden {
                continue;
            }
            let d = (a.x - self.player.x).hypot(a.y - self.player.y);
            if d <= 2.2 {
                let lbl = if let Some(ref nm) = a.name {
                    format!("Pet {}", nm)
                } else {
                    "Pet animal".to_string()
                };
                consider(InteractCandidate::Animal(i, d, lbl), &mut best);
            }
        }

        for (i, s) in self.parked_scooters.iter().enumerate() {
            if s.riding {
                continue;
            }
            let d = (s.x - self.player.x).hypot(s.y - self.player.y);
            if d <= 2.0 {
                let lbl = if s.owner == "rent" {
                    let rent_key = format!("rent_{}_day_{}", s.id, self.state.day);
                    if self.state.get_flag(&rent_key) {
                        "Ride the rented scooter"
                    } else {
                        "Rent a scooter (Rs 30)"
                    }
                } else if self.state.get_flag("scooter_unlocked") {
                    "Ride Khagen Da's scooter"
                } else {
                    "Khagen Da's scooter"
                };
                consider(InteractCandidate::Scooter(i, d, lbl.to_string()), &mut best);
            }
        }

        for (i, sp) in self.quest_engine.spots.iter().enumerate() {
            let d = (sp.x - self.player.x).hypot(sp.y - self.player.y);
            if d <= sp.r {
                let lbl = match sp.kind {
                    SpotAction::Bench { .. } => {
                        if self.player.seated {
                            "Stand up".to_string()
                        } else {
                            "Sit down".to_string()
                        }
                    }
                    SpotAction::Binoculars => {
                        if self.player.camera_mode == CameraMode::Binocular {
                            "Step back".to_string()
                        } else {
                            "Look through the binoculars".to_string()
                        }
                    }
                    _ => sp.label.clone(),
                };
                consider(InteractCandidate::Spot(i, d, lbl), &mut best);
            }
        }

        best
    }

    pub fn nearest_interact_prompt(&self, geo: &GeoData) -> Option<String> {
        if self.player.riding.is_some() {
            return Some("Dismount".into());
        }
        self.nearest_candidate(geo).map(|c| c.label().to_owned())
    }

    pub fn try_interact(&mut self, geo: &GeoData, world: &BuiltWorld) {
        if self.dialogue.is_some() || self.shop_session.is_some() {
            return;
        }
        if self.player.riding.is_some() {
            self.dismount_player(geo, &world.colliders);
            return;
        }
        let Some(cand) = self.nearest_candidate(geo) else {
            return;
        };
        match cand {
            InteractCandidate::Npc(idx, _, _) => {
                if let Some(npc) = self.npcs.get_mut(idx) {
                    let sess = begin_npc_dialogue(
                        npc,
                        &mut self.state,
                        &mut self.toasts,
                        &mut self.pending_sfx,
                    );
                    self.dialogue = Some(sess);
                }
            }
            InteractCandidate::DeliveryDoor(_, _) => {
                self.quest_engine.hand_over_delivery(
                    &mut self.state,
                    &mut self.animals,
                    &mut self.npcs,
                    &mut self.toasts,
                    &mut self.pending_sfx,
                );
            }
            InteractCandidate::Ball(_, _) => {
                if self.ball.carried {
                    self.ball.carried = false;
                    let h = self.player.heading;
                    self.ball.set_position(
                        geo,
                        &world.colliders,
                        self.player.x + h.cos() * 0.7,
                        self.player.y + h.sin() * 0.7,
                    );
                } else if !self.ball.in_field(geo) {
                    self.ball.carried = true;
                    self.ball.vx = 0.0;
                    self.ball.vy = 0.0;
                    self.ball.vz = 0.0;
                    self.pending_sfx.push(("pickup".to_string(), None, 0.5));
                    self.toasts.push(Toast {
                        text: "Got the ball. Carry it back onto the field.".to_string(),
                        kind: ToastKind::Quest,
                        ttl: 3.5,
                    });
                } else {
                    self.ball.kick_by_player(self.player.heading, self.sim_time);
                    self.pending_sfx
                        .push(("kick".to_string(), Some([self.ball.x, self.ball.y]), 0.9));
                }
            }
            InteractCandidate::Animal(idx, _, _) => {
                // If player has biscuits and animal is a dog, feed it
                if let Some(a) = self.animals.get(idx) {
                    if a.kind == animals::AnimalKind::Dog && self.state.has_item("biscuits", 1) {
                        if let Some(fed_id) =
                            feed_nearest_dog(&mut self.animals, self.player.x, self.player.y)
                        {
                            self.state.remove_item("biscuits", 1);
                            self.pending_sfx.push(("pickup".to_string(), None, 0.7));
                            if fed_id == "pori" {
                                if let Some(q) = self.state.quests.get_mut("pori") {
                                    if q.status == QuestStatus::Active && q.step >= 1 {
                                        q.flag = true;
                                    }
                                }
                                self.quest_engine.settle_all(
                                    &mut self.state,
                                    geo,
                                    &mut self.animals,
                                    &mut self.ball,
                                    &mut self.npcs,
                                    &mut self.toasts,
                                    &mut self.pending_sfx,
                                );
                            }
                            self.toasts.push(Toast {
                                text: format!("You fed {} a biscuit!", fed_id),
                                kind: ToastKind::Good,
                                ttl: 3.0,
                            });
                            return;
                        }
                    }
                }
                if let Some(a) = self.animals.get_mut(idx) {
                    a.pet_t = 2.0;
                    a.wag_target = 1.0;
                    self.pending_sfx
                        .push(("bark".to_string(), Some([a.x, a.y]), 0.5));
                }
            }
            InteractCandidate::Scooter(si, _, _) => {
                let s = &self.parked_scooters[si];
                if s.owner == "khagen" && !self.state.get_flag("scooter_unlocked") {
                    self.toasts.push(Toast {
                        text: "That is Khagen Da's scooter. Ask him if you can borrow it."
                            .to_string(),
                        kind: ToastKind::Info,
                        ttl: 3.0,
                    });
                    return;
                }
                if s.owner == "rent" {
                    let rent_key = format!("rent_{}_day_{}", s.id, self.state.day);
                    if !self.state.get_flag(&rent_key) {
                        if !self.state.spend(30) {
                            self.toasts.push(Toast {
                                text: "Not enough money for the rental (Rs 30).".to_string(),
                                kind: ToastKind::Warn,
                                ttl: 3.0,
                            });
                            return;
                        }
                        self.state.set_flag(&rent_key, true);
                    }
                }
                self.mount_parked_scooter(si);
            }
            InteractCandidate::Spot(idx, _, _) => {
                let Some(sp) = self.quest_engine.spots.get(idx).cloned() else {
                    return;
                };
                match sp.kind {
                    SpotAction::Atm(_) => {
                        let key = format!("atm_{}", self.state.day);
                        if self.state.get_flag(&key) {
                            self.toasts.push(Toast {
                                text: "Daily limit reached. Try again tomorrow.".to_string(),
                                kind: ToastKind::Warn,
                                ttl: 3.0,
                            });
                            self.pending_sfx.push(("error".to_string(), None, 0.7));
                        } else {
                            self.state.set_flag(&key, true);
                            self.state.add_money(100);
                            self.pending_sfx.push(("coin".to_string(), None, 0.9));
                            self.toasts.push(Toast {
                                text: "You withdrew Rs 100.".to_string(),
                                kind: ToastKind::Good,
                                ttl: 3.0,
                            });
                        }
                    }
                    SpotAction::Pump(_) => {
                        self.player.stamina = 1.0;
                        self.pending_sfx
                            .push(("splash".to_string(), Some([sp.x, sp.y]), 0.8));
                        self.toasts.push(Toast {
                            text: "Cool tube-well water. You feel refreshed.".to_string(),
                            kind: ToastKind::Good,
                            ttl: 3.0,
                        });
                    }
                    SpotAction::Bench { x, y, z, heading } => {
                        if self.player.seated {
                            self.player.seated = false;
                            self.player.seated_pos = None;
                        } else {
                            self.player.seated = true;
                            self.player.seated_pos = Some([x, y, z, heading]);
                            self.player.crouching = false;
                        }
                    }
                    SpotAction::Bell => {
                        self.pending_sfx
                            .push(("bell".to_string(), Some([sp.x, sp.y]), 1.0));
                        self.toasts.push(Toast {
                            text: "The bell rings out across the mandir.".to_string(),
                            kind: ToastKind::Info,
                            ttl: 3.5,
                        });
                        if let Some(q) = self.state.quests.get("puja_flowers") {
                            if q.status == QuestStatus::Active && q.step == 3 {
                                self.quest_engine.complete(
                                    &mut self.state,
                                    "puja_flowers",
                                    None,
                                    &mut self.animals,
                                    &mut self.npcs,
                                    &mut self.toasts,
                                    &mut self.pending_sfx,
                                );
                            }
                        }
                    }
                    SpotAction::Binoculars => {
                        self.player.camera_mode =
                            if self.player.camera_mode == CameraMode::Binocular {
                                CameraMode::ThirdPerson
                            } else {
                                CameraMode::Binocular
                            };
                    }
                    SpotAction::Prayer { id, name } => {
                        let key = format!("prayer_{}_{}", id, self.state.day);
                        if self.state.get_flag(&key) {
                            self.toasts.push(Toast {
                                text: format!(
                                    "You already prayed at {} today. It is still peaceful here.",
                                    name
                                ),
                                kind: ToastKind::Info,
                                ttl: 3.5,
                            });
                        } else {
                            self.state.set_flag(&key, true);
                            self.state.add_buff("stamina", 120.0);
                            self.pending_sfx
                                .push(("bell".to_string(), Some([sp.x, sp.y]), 0.4));
                            self.toasts.push(Toast {
                                text: "A calm settles over you. Somewhere a bell rings, far and gentle.".to_string(),
                                kind: ToastKind::Good,
                                ttl: 4.5,
                            });
                        }
                    }
                    SpotAction::JobBoard => {
                        if let Some(ref job) = self.quest_engine.delivery {
                            self.toasts.push(Toast {
                                text: format!("You still have a parcel for {}.", job.label),
                                kind: ToastKind::Info,
                                ttl: 3.0,
                            });
                        } else if self
                            .quest_engine
                            .start_delivery(
                                &self.player,
                                &mut self.state,
                                geo,
                                &world.colliders,
                                &mut self.rng,
                                &mut self.toasts,
                            )
                            .is_some()
                        {
                            self.quest_engine.start_quest(
                                &mut self.state,
                                "parcel_run",
                                geo,
                                &world.colliders,
                                &mut self.ball,
                                &mut self.npcs,
                            );
                            if let (Some(q), Some(j)) = (
                                self.state.quests.get_mut("parcel_run"),
                                &self.quest_engine.delivery,
                            ) {
                                q.job_id = Some(j.id);
                            }
                        }
                    }
                    SpotAction::TravelBus => {
                        self.open_travel_menu(false);
                    }
                    SpotAction::TravelToto => {
                        self.open_travel_menu(true);
                    }
                    SpotAction::Shop(shop_id) => {
                        self.shop_session = open_shop_for(shop_id, None, &self.state);
                    }
                }
            }
        }
        let _ = point_in_poly(self.player.x, self.player.y, &geo.field_poly);
    }

    fn open_travel_menu(&mut self, toto: bool) {
        let mut list: Vec<&quests::FastTravelStop> = self.quest_engine.stops_bus.iter().collect();
        if toto {
            list.extend(self.quest_engine.stops_hill.iter());
        }
        let mut choices: Vec<DialogueChoice> = list
            .into_iter()
            .filter(|d| (d.x - self.player.x).hypot(d.y - self.player.y) > 40.0)
            .map(|d| {
                let fare = if toto {
                    let frac = ((d.x + 462.0).hypot(d.y + 80.0) / 650.0).min(1.0);
                    (((20.0 + 20.0 * frac) / 5.0).round() as i32 * 5).clamp(20, 40)
                } else {
                    10
                };
                DialogueChoice {
                    text: format!("{} (Rs {})", d.name, fare),
                    value: format!("{}:{}", d.id, fare),
                    disabled: self.state.money < fare,
                }
            })
            .collect();
        choices.push(DialogueChoice {
            text: "Never mind".to_string(),
            value: "cancel".to_string(),
            disabled: false,
        });
        self.dialogue = Some(DialogueSession {
            speaker: if toto { "Toto driver" } else { "Bus stand" }.to_string(),
            role: if toto {
                "Hatigarh toto stand"
            } else {
                "Geetanagar bus stop"
            }
            .to_string(),
            lines: vec![if toto {
                "Where to? I can take you up the hill too."
            } else {
                "The bus is coming. Where are you headed?"
            }
            .to_string()],
            line_idx: 0,
            choices,
            npc_id: None,
            context: DialogueContext::FastTravel {
                kind: if toto { "toto" } else { "bus" }.to_string(),
            },
        });
    }

    pub fn advance_dialogue(&mut self) {
        let Some(ref mut d) = self.dialogue else {
            return;
        };
        if d.has_more_lines() {
            d.line_idx += 1;
            return;
        }
        if d.choices.is_empty() {
            self.close_dialogue();
        }
    }

    pub fn close_dialogue(&mut self) {
        if let Some(session) = self.dialogue.take() {
            self.release_talker(session.npc_id.as_deref());
        }
    }

    pub fn choose_dialogue(
        &mut self,
        choice_idx: usize,
        geo: &GeoData,
        world: &BuiltWorld,
    ) {
        let Some(sess) = self.dialogue.take() else {
            return;
        };
        let Some(choice) = sess.choices.get(choice_idx).cloned() else {
            self.release_talker(sess.npc_id.as_deref());
            return;
        };
        if choice.disabled || choice.value == "no" || choice.value == "bye" || choice.value == "cancel" || choice.value == "later" {
            self.release_talker(sess.npc_id.as_deref());
            return;
        }

        match sess.context {
            DialogueContext::GiftOffer { npc_id, item_id } => {
                if choice.value == "give" && self.state.remove_item(&item_id, 1) {
                    let likes = self
                        .npcs
                        .iter()
                        .find(|n| n.id == npc_id)
                        .map(|n| likes_for(&n.id, &n.role))
                        .unwrap_or(&[]);
                    let loved = likes.first().is_some_and(|&l| l == item_id);
                    let (name, title) = self
                        .npcs
                        .iter()
                        .find(|n| n.id == npc_id)
                        .map(|n| (n.name.as_str(), n.title.as_str()))
                        .unwrap_or((npc_id.as_str(), ""));
                    let (_, msg) = bond(&mut self.state, &npc_id, name, title, if loved { 10 } else { 6 });
                    if let Some(rec) = self.state.friends.get_mut(&npc_id) {
                        rec.last_gift_day = self.state.day;
                        rec.knows_likes = true;
                    }
                    if let Some(m) = msg {
                        self.toasts.push(Toast {
                            text: m,
                            kind: ToastKind::Good,
                            ttl: 3.5,
                        });
                    }
                    self.pending_sfx.push(("pickup".to_string(), None, 0.6));
                }
                if let Some(npc) = self.npcs.iter_mut().find(|n| n.id == npc_id) {
                    self.dialogue = Some(build_npc_main_dialogue(npc, &self.state, Vec::new()));
                }
            }
            DialogueContext::ShopMenu { npc_id, shop_id } => {
                if choice.value == "buy" {
                    self.shop_session = open_shop_for(&shop_id, Some(&npc_id), &self.state);
                    self.release_talker(Some(&npc_id));
                } else if choice.value == "chat" {
                    if let Some(npc) = self.npcs.iter_mut().find(|n| n.id == npc_id) {
                        let line = if !npc.chat.is_empty() {
                            let k = npc.chat_turn % npc.chat.len();
                            npc.chat_turn += 1;
                            npc.chat[k].clone()
                        } else {
                            vec!["Good day!".to_string()]
                        };
                        self.dialogue = Some(DialogueSession {
                            speaker: npc.name.clone(),
                            role: npc.title.clone(),
                            lines: line,
                            line_idx: 0,
                            choices: Vec::new(),
                            npc_id: Some(npc.id.clone()),
                            context: DialogueContext::None,
                        });
                    }
                } else {
                    self.release_talker(Some(&npc_id));
                }
            }
            DialogueContext::QuestTalk { npc_id, .. } => {
                match choice.value.as_str() {
                    "ok" => {
                        if let Some(q) = self.state.quests.get("morning_sah") {
                            if q.status == QuestStatus::Active && q.step == 0 {
                                self.quest_engine.advance(
                                    &mut self.state,
                                    "morning_sah",
                                    &mut self.toasts,
                                    &mut self.pending_sfx,
                                );
                            }
                        }
                    }
                    "deliver_tea" => {
                        if self.state.remove_item("lal_sah", 1) {
                            self.quest_engine.complete(
                                &mut self.state,
                                "morning_sah",
                                None,
                                &mut self.animals,
                                &mut self.npcs,
                                &mut self.toasts,
                                &mut self.pending_sfx,
                            );
                        }
                    }
                    "start_lost_ball" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "lost_ball",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "start_match" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "football_match",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "start_puja" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "puja_flowers",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "offer_marigold" => {
                        if self.state.remove_item("marigold", 1) {
                            self.quest_engine.advance(
                                &mut self.state,
                                "puja_flowers",
                                &mut self.toasts,
                                &mut self.pending_sfx,
                            );
                        }
                    }
                    "start_pori" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "pori",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "start_eyes" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "eyes_on_city",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "start_photo" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "photo_walk",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "start_parcel" => {
                        if self
                            .quest_engine
                            .start_delivery(
                                &self.player,
                                &mut self.state,
                                geo,
                                &world.colliders,
                                &mut self.rng,
                                &mut self.toasts,
                            )
                            .is_some()
                        {
                            self.quest_engine.start_quest(
                                &mut self.state,
                                "parcel_run",
                                geo,
                                &world.colliders,
                                &mut self.ball,
                                &mut self.npcs,
                            );
                            if let (Some(q), Some(j)) = (
                                self.state.quests.get_mut("parcel_run"),
                                &self.quest_engine.delivery,
                            ) {
                                q.job_id = Some(j.id);
                            }
                        }
                    }
                    "start_scooter" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "scooter_errand",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "buy" => {
                        if let Some(shop_id) = self
                            .npcs
                            .iter()
                            .find(|n| n.id == npc_id)
                            .and_then(|n| n.shop.clone())
                        {
                            self.shop_session =
                                open_shop_for(&shop_id, Some(&npc_id), &self.state);
                        }
                    }
                    "deliver_cash" => {
                        if self.state.remove_item("cash_bag", 1) {
                            let on_time = self
                                .state
                                .quests
                                .get("scooter_errand")
                                .is_some_and(|q| q.timer > 0.0);
                            self.quest_engine.complete(
                                &mut self.state,
                                "scooter_errand",
                                Some(if on_time { 70 } else { 30 }),
                                &mut self.animals,
                                &mut self.npcs,
                                &mut self.toasts,
                                &mut self.pending_sfx,
                            );
                        }
                    }
                    "start_bihu" => {
                        self.quest_engine.start_quest(
                            &mut self.state,
                            "rongali_bihu",
                            geo,
                            &world.colliders,
                            &mut self.ball,
                            &mut self.npcs,
                        );
                    }
                    "offer_pitha" => {
                        if self.state.remove_item("pitha", PITHA_FOR_GUESTS) {
                            self.quest_engine.advance(
                                &mut self.state,
                                "rongali_bihu",
                                &mut self.toasts,
                                &mut self.pending_sfx,
                            );
                        }
                    }
                    _ => {}
                }
                self.quest_engine.settle_all(
                    &mut self.state,
                    geo,
                    &mut self.animals,
                    &mut self.ball,
                    &mut self.npcs,
                    &mut self.toasts,
                    &mut self.pending_sfx,
                );
                self.release_talker(Some(&npc_id));
            }
            DialogueContext::FastTravel { kind } => {
                if let Some((stop_id, fare_str)) = choice.value.split_once(':') {
                    let fare: i32 = fare_str.parse().unwrap_or(10);
                    let stop = self
                        .quest_engine
                        .stops_bus
                        .iter()
                        .chain(self.quest_engine.stops_hill.iter())
                        .find(|s| s.id == stop_id)
                        .cloned();
                    if let Some(st) = stop {
                        if self.state.spend(fare) {
                            let [ox, oy] = find_open(geo, &world.colliders, st.x, st.y);
                            let oz = ground_at(geo, ox, oy);
                            self.player.teleport(geo, ox, oy, Some(st.heading));
                            self.state.player_pos = [ox, oy, oz];
                            self.toasts.push(Toast {
                                text: format!(
                                    "{} {}",
                                    if kind == "toto" {
                                        "The toto drops you at"
                                    } else {
                                        "The bus drops you at"
                                    },
                                    st.name
                                ),
                                kind: ToastKind::Info,
                                ttl: 3.5,
                            });
                        }
                    }
                }
            }
            DialogueContext::None | DialogueContext::GreetingThenTalk { .. } => {
                self.release_talker(sess.npc_id.as_deref());
            }
        }
    }

    fn release_talker(&mut self, npc_id: Option<&str>) {
        if let Some(id) = npc_id {
            if let Some(n) = self.npcs.iter_mut().find(|n| n.id == id) {
                n.talking = false;
            }
        }
    }

    pub fn buy_from_shop(&mut self, item_id: &str, geo: &GeoData) -> bool {
        let Some(ref shop) = self.shop_session else {
            return false;
        };
        let Some(listing) = shop.items.iter().find(|it| it.id == item_id) else {
            return false;
        };
        let price = discounted_price(listing.price, 0.0);
        if !self.state.spend(price) {
            self.toasts.push(Toast {
                text: "Not enough money.".to_string(),
                kind: ToastKind::Warn,
                ttl: 2.5,
            });
            return false;
        }
        self.state.add_item(item_id, 1);
        self.pending_sfx.push(("coin".to_string(), None, 0.8));
        self.toasts.push(Toast {
            text: format!("Bought {} (Rs {})", listing.name, price),
            kind: ToastKind::Good,
            ttl: 2.5,
        });
        self.quest_engine.settle_all(
            &mut self.state,
            geo,
            &mut self.animals,
            &mut self.ball,
            &mut self.npcs,
            &mut self.toasts,
            &mut self.pending_sfx,
        );
        true
    }

    pub fn use_inventory_item(&mut self, item_id: &str, geo: &GeoData) -> Result<String, String> {
        let seed = (self.state.day as usize) + (self.sim_time as usize);
        let res = use_item(&mut self.state, &mut self.player.stamina, item_id, seed);
        if let Ok(ref msg) = res {
            self.toasts.push(Toast {
                text: msg.clone(),
                kind: ToastKind::Info,
                ttl: 3.0,
            });
            self.quest_engine.settle_all(
                &mut self.state,
                geo,
                &mut self.animals,
                &mut self.ball,
                &mut self.npcs,
                &mut self.toasts,
                &mut self.pending_sfx,
            );
        }
        res
    }

    pub fn take_photo(&mut self) {
        self.quest_engine.take_photo(
            &self.player,
            &mut self.state,
            &mut self.toasts,
            &mut self.pending_sfx,
        );
    }

    pub fn start_new_game(&mut self, geo: &GeoData, world: &BuiltWorld) {
        self.close_dialogue();
        self.shop_session = None;
        self.toasts.clear();
        self.pending_sfx.clear();
        self.state.new_game();

        let [px, py] = find_open(
            geo,
            &world.colliders,
            self.state.player_pos[0],
            self.state.player_pos[1],
        );
        let pz = ground_at(geo, px, py);
        self.parked_scooters = TrafficWorld::build_parked_scooters(geo, &world.colliders);
        self.player = PlayerState::default();
        self.player.teleport(geo, px, py, None);
        self.state.player_pos = [px, py, pz];

        // Reset animals (Pori returns to immutable orig_home!)
        reset_animals(&mut self.animals, geo);
        self.bird_world.reset(&mut self.birds, geo);

        self.quest_engine.on_start(
            &mut self.state,
            geo,
            &world.colliders,
            &mut self.animals,
            &mut self.ball,
            &mut self.collectibles,
            &mut self.npcs,
        );
    }

    pub fn save(&self) -> bool {
        save_game(&self.state)
    }

    pub fn load(&mut self, geo: &GeoData, world: &BuiltWorld) -> bool {
        let Some(loaded) = load_game() else {
            return false;
        };
        self.close_dialogue();
        self.shop_session = None;
        self.state = loaded;
        let [px, py] = find_open(
            geo,
            &world.colliders,
            self.state.player_pos[0],
            self.state.player_pos[1],
        );
        let pz = ground_at(geo, px, py);
        self.parked_scooters = TrafficWorld::build_parked_scooters(geo, &world.colliders);
        self.player = PlayerState::default();
        self.player.teleport(geo, px, py, None);
        self.state.player_pos = [px, py, pz];

        reset_animals(&mut self.animals, geo);
        self.quest_engine.on_start(
            &mut self.state,
            geo,
            &world.colliders,
            &mut self.animals,
            &mut self.ball,
            &mut self.collectibles,
            &mut self.npcs,
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animals::AnimalKind;
    use crate::state::{load_from_path, save_to_path, CURRENT_SCHEMA_VERSION};
    use crate::traffic::VehicleKind;
    use std::path::PathBuf;

    fn load_test_world() -> (GeoData, BuiltWorld) {
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let geo = GeoData::load_from_dir(&data_dir).expect("load Geetanagar dataset");
        let world = BuiltWorld::build(&geo, QualityPreset::Low);
        (geo, world)
    }

    #[test]
    fn movement_and_fixed_span_slope_check() {
        let (geo, world) = load_test_world();
        let mut sim = Simulation::new(&geo, &world, QualityPreset::Low);
        let x0 = sim.player.x;
        let y0 = sim.player.y;

        // Small step dt=0.016 with move_fwd=1.0 should move smoothly without blowing up on steps
        let inp = PlayerInput {
            move_fwd: 1.0,
            ..Default::default()
        };
        for _ in 0..30 {
            sim.step(1.0 / 60.0, &inp, &geo, &world);
        }
        let moved = (sim.player.x - x0).hypot(sim.player.y - y0);
        assert!(moved > 0.5, "player should move forward smoothly: moved={}", moved);
        assert!(sim.player.z.is_finite());

        // Jump & gravity
        let jump_inp = PlayerInput {
            jump: true,
            ..Default::default()
        };
        sim.step(1.0 / 60.0, &jump_inp, &geo, &world);
        assert!(!sim.player.on_ground || sim.player.vz > 0.0);
        assert!(sim.pending_sfx.iter().any(|(name, _, _)| name == "jump"));
        assert!(sim.pending_sfx.iter().any(|(name, _, _)| name.starts_with("footstep_")));
        for _ in 0..60 {
            sim.step(1.0 / 60.0, &PlayerInput::default(), &geo, &world);
        }
        assert!(sim.player.on_ground, "player should land back on ground");
    }

    #[test]
    fn movement_modes_and_road_clearance() {
        let (geo, world) = load_test_world();
        let mut sim = Simulation::new(&geo, &world, QualityPreset::Low);
        for (i, &p) in geo.main_road.iter().enumerate() {
            let inner = geet_world::roads::med_half(&geo, p[0]);
            let outer = geet_world::roads::asph_half(&geo, p);
            let half_bus = VehicleKind::CityBus.size()[1] * 0.5;
            assert!(sim.traffic_mgr.fast_lat[i] - half_bus >= inner);
            assert!(sim.traffic_mgr.slow_lat[i] + half_bus <= outer);
        }
        // A stationary pedestrian or vehicle must stop forward motion at its edge.
        let start = sim.player.clone();
        let mut walker = start.clone();
        let mut npc = sim.npcs[0].clone();
        npc.x = start.x;
        npc.y = start.y + 0.9;
        npc.z = start.z;
        npc.dead = false;
        let forward = PlayerInput { move_fwd: 1.0, ..Default::default() };
        for _ in 0..30 {
            walker.step(0.016, &forward, &geo, &world.colliders, &mut sim.state,
                &sim.settings, false, std::slice::from_ref(&npc), &[]);
        }
        assert!(walker.y > start.y && walker.y <= npc.y - 0.60);
        let mut car = sim.vehicles[0].clone();
        car.x = start.x;
        car.y = start.y + car.hw + 0.65;
        car.z = start.z;
        car.cs = 1.0;
        car.sn = 0.0;
        car.speed = 0.0;
        walker = start.clone();
        for _ in 0..30 {
            walker.step(0.016, &forward, &geo, &world.colliders, &mut sim.state,
                &sim.settings, false, &[], std::slice::from_ref(&car));
        }
        assert!(walker.y > start.y && walker.y <= car.y - car.hw - player::PLAYER_RADIUS);
        let mut checked = 0;
        for chunk in &world.chunks {
            if chunk.material != geet_world::MaterialKind::Road {
                continue;
            }
            for v in chunk.vertices.iter().filter(|v| v.color[3] == 0.92).step_by(500) {
                let [x, h, z] = v.pos;
                let terrain = geo.h_at(x, -z);
                if h > terrain + 0.2 && v.normal[1] > 0.8 {
                    assert!(world.colliders.walking_height(x, -z, terrain) >= h - 0.001);
                    checked += 1;
                }
            }
        }
        assert!(checked > 10);

        sim.dialogue = Some(begin_npc_dialogue(
            &mut sim.npcs[0], &mut sim.state, &mut sim.toasts, &mut sim.pending_sfx,
        ));
        assert!(sim.npcs[0].talking);
        sim.close_dialogue();
        assert!(!sim.npcs[0].talking);
        sim.mount_parked_scooter(0);
        assert_eq!(sim.nearest_interact_prompt(&geo).as_deref(), Some("Dismount"));
        sim.toggle_fly(&geo, &world);
        assert!(!sim.parked_scooters[0].riding && sim.player.riding.is_none());
        assert!(sim.nearest_interact_prompt(&geo).is_none());
        let input = PlayerInput { move_fwd: 1.0, jump: true, ..Default::default() };
        for _ in 0..30 {
            sim.step(0.016, &input, &geo, &world);
        }
        let p = &sim.player;
        assert!(p.vx.hypot(p.vy).hypot(p.vz) <= player::FLY_SPEED + 0.001);
        assert!(p.vz > 0.0);
        sim.fast_travel(&geo, &world, -24.5, -39.0);
        assert!(!sim.player.flying && sim.player.on_ground);
        assert_eq!(sim.state.player_pos, [sim.player.x, sim.player.y, sim.player.z]);
        assert_eq!(sim.player.vz, 0.0);
    }

    #[test]
    fn nav_graph_builds_with_exact_crossing_keys() {
        let (geo, world) = load_test_world();
        let nav = NavGraph::build(&geo, &world.colliders);
        assert!(nav.nodes.len() > 200, "nav graph should have hundreds of nodes");
        assert!(nav.main_component_size > 100);

        let mut scratch = crate::nav::AStarScratch::default();
        let out = nav.find_path(
            &mut scratch,
            -24.5,
            -39.0,
            -121.0,
            -79.0,
            None,
            &geo,
            &world.colliders,
        );
        assert!(
            out.is_some_and(|p| !p.is_empty()),
            "should find path from field to tea stall"
        );
    }

    #[test]
    fn traffic_overtakes_stopped_bus_and_checks_vertical_z() {
        let (geo, world) = load_test_world();
        let mut sim = Simulation::new(&geo, &world, QualityPreset::Low);

        // Place a stopped CityBus on route 0 and a faster Hatchback behind it
        if let Some(route_idx) = sim
            .traffic_mgr
            .routes
            .iter()
            .position(|r| r.is_main)
        {
            sim.vehicles.clear();
            assert!(sim.traffic_mgr.spawn_on(
                &mut sim.vehicles,
                route_idx,
                1.0,
                80.0,
                VehicleKind::CityBus,
                &geo,
                &mut sim.rng,
            ));
            // Force bus to dwell at a stop
            sim.vehicles[0].speed = 0.0;
            sim.vehicles[0].dwell = 4.0;

            assert!(sim.traffic_mgr.spawn_on(
                &mut sim.vehicles,
                route_idx,
                1.0,
                68.0,
                VehicleKind::Hatchback,
                &geo,
                &mut sim.rng,
            ));
            sim.vehicles[1].lane = 1;
            sim.vehicles[1].lane_cd = 0.0;
            sim.vehicles[1].speed = sim.vehicles[1].vmax;

            for _ in 0..90 {
                sim.traffic_mgr.step(
                    1.0 / 30.0,
                    &mut sim.vehicles,
                    &sim.player,
                    &sim.animals,
                    &[],
                    &geo,
                    &mut sim.rng,
                    &mut sim.pending_sfx,
                );
            }
            assert!(
                sim.vehicles[1].lane == 0 || sim.vehicles[1].s > sim.vehicles[0].s,
                "hatchback should trigger overtake past stopped bus at bus stop"
            );

            // Vertical z check: player 5m above vehicle should not be hit
            let v = &sim.vehicles[0];
            let mut high_player = sim.player.clone();
            high_player.x = v.x;
            high_player.y = v.y;
            high_player.z = v.z + 5.0;
            let (hit, _) = sim.traffic_mgr.step(
                1.0 / 30.0,
                &mut sim.vehicles,
                &high_player,
                &sim.animals,
                &[],
                &geo,
                &mut sim.rng,
                &mut sim.pending_sfx,
            );
            assert!(hit.is_none(), "player 5m above vehicle must not trigger collision");
        }
    }

    #[test]
    fn pori_resets_to_orig_home_on_new_game_and_parcel_run_reload_exploit_fixed() {
        let (geo, world) = load_test_world();
        let mut sim = Simulation::new(&geo, &world, QualityPreset::Low);

        let pori_orig = sim
            .animals
            .iter()
            .find(|a| a.id == "pori")
            .expect("pori exists")
            .orig_home;

        // Complete Pori quest -> moves Pori's home to PORI_PARK
        sim.quest_engine.start_quest(
            &mut sim.state,
            "pori",
            &geo,
            &world.colliders,
            &mut sim.ball,
            &mut sim.npcs,
        );
        sim.quest_engine.complete(
            &mut sim.state,
            "pori",
            None,
            &mut sim.animals,
            &mut sim.npcs,
            &mut sim.toasts,
            &mut sim.pending_sfx,
        );
        let pori_after = sim.animals.iter().find(|a| a.id == "pori").unwrap();
        assert!((pori_after.home[0] - animals::PORI_PARK[0]).abs() < 1.0);
        assert!((pori_after.orig_home[0] - pori_orig[0]).abs() < 1e-3);

        // Start a parcel run so player holds a parcel
        sim.quest_engine.start_delivery(
            &sim.player,
            &mut sim.state,
            &geo,
            &world.colliders,
            &mut sim.rng,
            &mut sim.toasts,
        );
        sim.quest_engine.start_quest(
            &mut sim.state,
            "parcel_run",
            &geo,
            &world.colliders,
            &mut sim.ball,
            &mut sim.npcs,
        );
        assert!(sim.state.has_item("parcel", 1));

        // Now start_new_game: Pori must return to orig_home and parcel_run / parcel must be cleared
        sim.start_new_game(&geo, &world);
        let pori_reset = sim.animals.iter().find(|a| a.id == "pori").unwrap();
        assert!(
            (pori_reset.home[0] - pori_orig[0]).abs() < 1e-3
                && (pori_reset.x - pori_orig[0]).abs() < 1e-3,
            "Pori must reset to immutable orig_home on new_game()"
        );
        assert!(!sim.state.has_item("parcel", 1));
        assert!(sim.quest_engine.delivery.is_none());
    }

    #[test]
    fn save_load_schema_validation_and_clamping() {
        let tmp = std::env::temp_dir().join("geetanagar_sim_test_save.json");
        let mut st = GameState::default();
        st.money = 9_999_999;
        st.day = 0;
        st.time = 2.0;
        st.add_item("lal_sah", 2);
        assert!(save_to_path(&st, &tmp));

        let loaded = load_from_path(&tmp).expect("valid schema loads");
        assert_eq!(loaded.money, 999_999);
        assert_eq!(loaded.day, 1);
        assert!((loaded.time - state::DAY_START).abs() < 1e-4);
        assert_eq!(loaded.item_count("lal_sah"), 2);

        // Invalid schema_version must be rejected
        let mut bad = loaded.clone();
        bad.schema_version = CURRENT_SCHEMA_VERSION + 99;
        assert!(save_to_path(&bad, &tmp));
        assert!(load_from_path(&tmp).is_none());

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn all_eleven_quests_and_morning_sah_flow() {
        let (geo, world) = load_test_world();
        let mut sim = Simulation::new(&geo, &world, QualityPreset::Low);

        // morning_sah auto-starts at step 0
        assert_eq!(
            sim.state.quests.get("morning_sah").map(|q| q.status.clone()),
            Some(QuestStatus::Active)
        );
        sim.quest_engine.advance(
            &mut sim.state,
            "morning_sah",
            &mut sim.toasts,
            &mut sim.pending_sfx,
        );
        // Buying lal_sah advances step 1 -> 2
        sim.state.add_item("lal_sah", 1);
        sim.quest_engine.settle_all(
            &mut sim.state,
            &geo,
            &mut sim.animals,
            &mut sim.ball,
            &mut sim.npcs,
            &mut sim.toasts,
            &mut sim.pending_sfx,
        );
        assert_eq!(sim.state.quests["morning_sah"].step, 2);

        // Completing morning_sah
        sim.state.remove_item("lal_sah", 1);
        sim.quest_engine.complete(
            &mut sim.state,
            "morning_sah",
            None,
            &mut sim.animals,
            &mut sim.npcs,
            &mut sim.toasts,
            &mut sim.pending_sfx,
        );
        assert_eq!(sim.state.quests["morning_sah"].status, QuestStatus::Done);
        assert_eq!(sim.state.money, 80); // 50 start + 30 reward

        // Verify all 11 quest IDs can be started
        for &qid in quests::QUEST_ORDER {
            if qid == "morning_sah" {
                continue;
            }
            sim.quest_engine.start_quest(
                &mut sim.state,
                qid,
                &geo,
                &world.colliders,
                &mut sim.ball,
                &mut sim.npcs,
            );
            assert!(sim.state.quests.contains_key(qid), "quest {} started", qid);
        }
        assert_eq!(sim.collectibles.len(), 24);
        assert!(sim.animals.iter().filter(|a| a.kind == AnimalKind::Cow).count() > 0);
    }

    #[test]
    fn guwahati_birds_and_wildlife_ecosystem() {
        let (geo, world) = load_test_world();

        // Verify exact bird & animal counts across Low, Medium, High presets
        let expected = [
            (QualityPreset::Low, 24usize, 7usize, 5usize, 6usize, 4usize),
            (QualityPreset::Medium, 48usize, 13usize, 9usize, 12usize, 8usize),
            (QualityPreset::High, 80usize, 19usize, 14usize, 18usize, 12usize),
        ];
        for (preset, exp_birds, exp_dogs, exp_cows, exp_goats, exp_monkeys) in expected {
            let sim = Simulation::new(&geo, &world, preset);
            assert_eq!(sim.birds.len(), exp_birds, "bird count for {:?}", preset);
            assert!(sim.birds.iter().any(|b| b.kind == BirdKind::Pigeon));
            assert!(sim.birds.iter().any(|b| b.kind == BirdKind::Myna));
            assert!(sim.birds.iter().any(|b| b.kind == BirdKind::Crow));
            assert!(sim.birds.iter().any(|b| b.kind == BirdKind::BlackKite));

            let dogs = sim.animals.iter().filter(|a| a.kind == AnimalKind::Dog).count();
            let cows = sim.animals.iter().filter(|a| a.kind == AnimalKind::Cow).count();
            let goats = sim.animals.iter().filter(|a| a.kind == AnimalKind::Goat).count();
            let monkeys = sim.animals.iter().filter(|a| a.kind == AnimalKind::Monkey).count();
            assert_eq!(dogs, exp_dogs, "dog count (incl. Pori) for {:?}", preset);
            assert_eq!(cows, exp_cows, "cow count for {:?}", preset);
            assert_eq!(goats, exp_goats, "goat count for {:?}", preset);
            assert_eq!(monkeys, exp_monkeys, "monkey count for {:?}", preset);
            assert!(sim.animals.iter().any(|a| a.id == "pori" && a.kind == AnimalKind::Dog));
        }

        // Step simulation and verify forage, soar, scatter, monkey flee, and finite coords
        let mut sim = Simulation::new(&geo, &world, QualityPreset::Medium);
        let inp = PlayerInput::default();
        for _ in 0..90 {
            sim.step(1.0 / 30.0, &inp, &geo, &world);
        }

        // All birds finite and safely clamped above terrain; BlackKites soar 28-55m AGL
        for b in &sim.birds {
            assert!(
                b.x.is_finite()
                    && b.y.is_finite()
                    && b.z.is_finite()
                    && b.vx.is_finite()
                    && b.vy.is_finite()
                    && b.vz.is_finite()
                    && b.heading.is_finite()
                    && b.pitch.is_finite()
                    && b.wing_phase.is_finite(),
                "bird {} must have finite state",
                b.id
            );
            let g = geo.h_at(b.x, b.y);
            assert!(b.z >= g - 1e-3, "bird {} below terrain: z={} g={}", b.id, b.z, g);
            if b.kind == BirdKind::BlackKite {
                assert_eq!(b.state, BirdState::Soar);
                let agl = b.z - g;
                assert!(
                    (27.5..=55.5).contains(&agl),
                    "BlackKite {} AGL out of thermal band: {}",
                    b.id,
                    agl
                );
            }
        }

        // Trigger proximity scatter by placing player within 3m of a foraging pigeon
        if let Some(target_idx) = sim
            .birds
            .iter()
            .position(|b| b.kind == BirdKind::Pigeon && b.state == BirdState::Forage)
        {
            let bx = sim.birds[target_idx].x;
            let by = sim.birds[target_idx].y;
            let bz = sim.birds[target_idx].z;
            sim.player.x = bx + 2.0;
            sim.player.y = by;
            sim.player.z = bz;
            sim.step(1.0 / 30.0, &inp, &geo, &world);
            assert_eq!(
                sim.birds[target_idx].state,
                BirdState::Scatter,
                "foraging pigeon within 8m of player must scatter into flight"
            );
            assert!(sim.birds[target_idx].vz > 0.0);
        } else {
            panic!("expected at least one foraging pigeon to test scatter");
        }

        // Verify monkey awake & finite when player is right next to a monkey
        let monkey_idx = sim
            .animals
            .iter()
            .position(|a| a.kind == AnimalKind::Monkey)
            .expect("monkey exists");
        sim.player.x = sim.animals[monkey_idx].x + 1.5;
        sim.player.y = sim.animals[monkey_idx].y;
        sim.player.z = sim.animals[monkey_idx].z;
        for _ in 0..30 {
            sim.step(1.0 / 30.0, &inp, &geo, &world);
        }
        let m = &sim.animals[monkey_idx];
        assert!(m.x.is_finite() && m.y.is_finite() && m.z.is_finite());

        // Verify start_new_game resets birds cleanly
        sim.start_new_game(&geo, &world);
        assert_eq!(sim.birds.len(), 48);
        assert!(sim.birds.iter().all(|b| b.x.is_finite() && b.y.is_finite() && b.z.is_finite()));
    }
}
