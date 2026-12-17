use crate::{Npc, Vehicle};
use crate::state::{GameSettings, GameState};
use crate::world_helpers::{find_open, ground_at, walkable, walking_height, wrap_pi};
use geet_data::{class_id, GeoData};
use geet_world::ColliderGrid;
use glam::Vec2;
use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_PI_2;

pub const WALK_SPEED: f32 = 3.4;
pub const SPRINT_SPEED: f32 = 7.2;
pub const FLY_SPEED: f32 = 16.0;
pub const FLY_FAST_SPEED: f32 = 42.0;
pub const SPEED_BUFF_MULT: f32 = 1.25;
pub const ACCEL: f32 = 18.0;
pub const TURN_MAX: f32 = 10.0;
pub const CROUCH_SPEED: f32 = 0.45;
pub const CROUCH_DROP: f32 = 0.5;
pub const TURN_GAIN: f32 = 11.0;
pub const TURN_LAG: f32 = 22.0;
pub const JUMP_V: f32 = 4.2;
pub const GRAVITY: f32 = 14.0;
pub const COYOTE_TIME: f32 = 0.10;
pub const MAX_SLOPE: f32 = 1.2;
pub const KERB_STEP: f32 = 0.45;
pub const STAM_DRAIN: f32 = 0.16;
pub const STAM_REGEN: f32 = 0.12;
pub const STAM_RESUME: f32 = 0.20;

pub const RIDE_LIFT: f32 = 0.35;
pub const RIDE_ACCEL: f32 = 3.5;
pub const RIDE_BRAKE: f32 = 8.0;
pub const RIDE_DRAG: f32 = 1.2;
pub const RIDE_MAX_SPEED: f32 = 12.0;
pub const RIDE_RADIUS: f32 = 0.6;
pub const PLAYER_RADIUS: f32 = 0.35;

pub const KNOCK_V: f32 = 5.0;
pub const KNOCK_T: f32 = 0.4;
pub const FALL_T: f32 = 1.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    ThirdPerson,
    FirstPerson,
    Binocular,
}

#[derive(Debug, Clone, Default)]
pub struct PlayerInput {
    pub move_fwd: f32,
    pub move_right: f32,
    pub look_dx: f32,
    pub look_dy: f32,
    pub sprint: bool,
    pub crouch: bool,
    pub jump: bool,
    pub interact: bool,
    pub mount_toggle: bool,
}

#[derive(Debug, Clone)]
pub struct PlayerState {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub vx: f32,
    pub vy: f32,
    pub vz: f32,
    pub heading: f32,
    pub pitch: f32,
    pub on_ground: bool,
    pub sprinting: bool,
    pub crouching: bool,
    pub flying: bool,
    pub stamina: f32,
    pub riding: Option<usize>,
    pub seated: bool,
    pub camera_mode: CameraMode,
    pub camera_dist: f32,
    // Runtime helpers
    pub speed: f32,
    pub yaw: f32,
    pub exhausted: bool,
    pub jump_buf: f32,
    pub coyote_t: f32,
    pub fall_t: f32,
    pub knock_t: f32,
    pub knock_dir: [f32; 2],
    pub gait_phase: f32,
    pub step_t: f32,
    pub crouch_k: f32,
    pub turn_v: f32,
    pub vehicle_speed: f32,
    pub vehicle_roll: f32,
    pub stuck_t: f32,
    pub safe_pos: [f32; 3],
    pub safe_heading: f32,
    pub seated_pos: Option<[f32; 4]>, // x, y, z, heading
    prev_crouch: bool,
    prev_jump: bool,
}

impl Default for PlayerState {
    fn default() -> Self {
        Self {
            x: -24.5,
            y: -39.0,
            z: 0.0,
            vx: 0.0,
            vy: 0.0,
            vz: 0.0,
            heading: FRAC_PI_2,
            pitch: -0.12,
            on_ground: true,
            sprinting: false,
            crouching: false,
            flying: false,
            stamina: 1.0,
            riding: None,
            seated: false,
            camera_mode: CameraMode::ThirdPerson,
            camera_dist: 5.2,
            speed: 0.0,
            yaw: 0.0,
            exhausted: false,
            jump_buf: 0.0,
            coyote_t: 0.0,
            fall_t: 0.0,
            knock_t: 0.0,
            knock_dir: [0.0, 0.0],
            gait_phase: 0.0,
            step_t: 0.25,
            crouch_k: 0.0,
            turn_v: 0.0,
            vehicle_speed: 0.0,
            vehicle_roll: 0.0,
            stuck_t: 0.0,
            safe_pos: [-24.5, -39.0, 0.0],
            safe_heading: FRAC_PI_2,
            seated_pos: None,
            prev_crouch: false,
            prev_jump: false,
        }
    }
}

// Allow a player who starts overlapped to step out, but never move deeper.
fn clear_of_actors(from: Vec2, to: Vec2, z: f32, npcs: &[Npc], vehicles: &[Vehicle]) -> bool {
    for n in npcs {
        if n.dead || (n.z - z).abs() > 1.5 {
            continue;
        }
        let pos = Vec2::new(n.x, n.y);
        let gap = to.distance_squared(pos);
        if gap < 0.60 * 0.60 && gap < from.distance_squared(pos) {
            return false;
        }
    }
    for v in vehicles {
        // Moving vehicles have a separate impact and knockback response.
        if v.speed > 2.0 || (v.z - z).abs() >= 1.8 {
            continue;
        }
        let clearance = |p: Vec2| {
            let delta = p - Vec2::new(v.x, v.y);
            let axis = Vec2::new(v.cs, v.sn);
            let along = delta.dot(axis).abs() - v.hl;
            let across = delta.perp_dot(axis).abs() - v.hw;
            along.max(across)
        };
        let gap = clearance(to);
        if gap < PLAYER_RADIUS && gap < clearance(from) {
            return false;
        }
    }
    true
}

impl PlayerState {
    pub fn teleport(&mut self, geo: &GeoData, x: f32, y: f32, heading: Option<f32>) {
        self.x = x;
        self.y = y;
        self.seated = false;
        self.seated_pos = None;
        self.sprinting = false;
        self.crouching = false;
        self.crouch_k = 0.0;
        self.stuck_t = 0.0;
        self.jump_buf = 0.0;
        self.gait_phase = 0.0;
        self.z = ground_at(geo, x, y);
        self.vx = 0.0;
        self.vy = 0.0;
        self.vz = 0.0;
        self.speed = 0.0;
        self.on_ground = true;
        self.flying = false;
        self.coyote_t = 0.0;
        self.knock_t = 0.0;
        self.fall_t = 0.0;
        self.turn_v = 0.0;
        if let Some(h) = heading {
            self.heading = h;
            self.yaw = FRAC_PI_2 - h;
        }
        self.safe_pos = [self.x, self.y, self.z];
        self.safe_heading = self.heading;
    }

    pub fn toggle_fly(&mut self, geo: &GeoData) {
        self.flying = !self.flying;
        self.speed = 0.0;
        self.sprinting = false;
        self.knock_t = 0.0;
        self.fall_t = 0.0;
        self.coyote_t = 0.0;
        self.jump_buf = 0.0;
        self.vx = 0.0;
        self.vy = 0.0;
        self.vz = 0.0;
        self.crouching = false;
        if self.flying {
            self.riding = None;
            self.seated = false;
            self.seated_pos = None;
            self.on_ground = false;
            let g = ground_at(geo, self.x, self.y);
            if self.z < g + 1.2 {
                self.z = g + 1.2;
            }
        } else {
            let g = ground_at(geo, self.x, self.y);
            if self.z <= g + 0.15 {
                self.z = g;
                self.on_ground = true;
            } else {
                self.on_ground = false;
            }
        }
    }

    pub fn set_camera_mode(&mut self, mode: CameraMode) {
        self.camera_mode = mode;
        if mode == CameraMode::ThirdPerson {
            self.pitch = self.pitch.clamp(-1.05, 0.72);
        } else {
            self.pitch = self.pitch.clamp(-1.3, 1.3);
        }
        if mode == CameraMode::Binocular {
            self.vx = 0.0;
            self.vy = 0.0;
        }
    }

    pub fn apply_hit(&mut self, dx: f32, dy: f32) {
        if self.flying {
            return;
        }
        if self.seated {
            self.seated = false;
            self.seated_pos = None;
        }
        self.crouching = false;
        let len = dx.hypot(dy).max(1e-4);
        self.knock_dir = [dx / len, dy / len];
        self.knock_t = KNOCK_T;
        self.fall_t = FALL_T;
        self.vx = 0.0;
        self.vy = 0.0;
    }

    /// Check if a candidate position `(nx, ny)` from `(ox, oy)` is standable with fixed-span slope check.
    pub fn can_stand(
        geo: &GeoData,
        colliders: &ColliderGrid,
        nx: f32,
        ny: f32,
        ox: f32,
        oy: f32,
        h0: f32,
    ) -> bool {
        if !walkable(geo, colliders, nx, ny) {
            return false;
        }
        // Fixed-span slope check: max(dist, 0.25) prevents slow walking from dividing by tiny dt*speed
        let dist = (nx - ox).hypot(ny - oy).max(0.25);
        if (ground_at(geo, nx, ny) - h0) / dist >= MAX_SLOPE {
            return false;
        }
        true
    }

    /// Check if a vehicle can move to `(nx, ny)` from `(ox, oy)`.
    pub fn can_ride(
        geo: &GeoData,
        colliders: &ColliderGrid,
        nx: f32,
        ny: f32,
        ox: f32,
        oy: f32,
        h0: f32,
        heading: f32,
        dir_sign: f32,
    ) -> bool {
        let c = geo.cls_at(nx, ny);
        if c == class_id::BUILDING || c == class_id::SHOP || c == class_id::OUTSIDE {
            return false;
        }
        let hx = heading.cos() * RIDE_RADIUS * dir_sign;
        let hy = heading.sin() * RIDE_RADIUS * dir_sign;
        if !walkable(geo, colliders, nx + hx, ny + hy)
            || colliders.blocked_by_seg(Vec2::new(nx, ny), RIDE_RADIUS)
        {
            return false;
        }
        let dist = (nx - ox).hypot(ny - oy).max(0.25);
        if (ground_at(geo, nx, ny) - h0) / dist >= MAX_SLOPE
            || walking_height(geo, colliders, nx, ny) - walking_height(geo, colliders, ox, oy) > 0.15
        {
            return false;
        }
        true
    }

    pub fn step(
        &mut self,
        dt: f32,
        input: &PlayerInput,
        geo: &GeoData,
        colliders: &ColliderGrid,
        state: &mut GameState,
        settings: &GameSettings,
        ui_blocked: bool,
        npcs: &[Npc],
        vehicles: &[Vehicle],
    ) -> Option<f32> {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return None;
        }

        // Camera look
        let sens = settings.sens.clamp(0.1, 5.0);
        let zoom_scale = if self.camera_mode == CameraMode::Binocular {
            0.25
        } else {
            1.0
        };
        let inv_y = if settings.invert_y { -1.0 } else { 1.0 };
        self.yaw = wrap_pi(self.yaw + input.look_dx * sens * zoom_scale);
        self.pitch -= input.look_dy * sens * zoom_scale * inv_y;
        self.pitch = if self.camera_mode == CameraMode::ThirdPerson {
            self.pitch.clamp(-1.05, 0.72)
        } else {
            self.pitch.clamp(-1.3, 1.3)
        };

        let binoc = self.camera_mode == CameraMode::Binocular;
        let free = !ui_blocked && !binoc && self.fall_t <= 0.0;

        let jump_pressed = input.jump && !self.prev_jump;
        let crouch_pressed = input.crouch && !self.prev_crouch;
        self.prev_jump = input.jump;
        self.prev_crouch = input.crouch;

        if jump_pressed && free && !self.flying {
            self.jump_buf = 0.12;
            self.crouching = false;
        } else {
            self.jump_buf = (self.jump_buf - dt).max(0.0);
        }

        if free && self.riding.is_none() && !self.seated && !self.flying {
            if crouch_pressed && self.on_ground {
                self.crouching = !self.crouching;
            } else if input.sprint {
                self.crouching = false;
            }
        }
        let target_ck = if self.crouching { 1.0 } else { 0.0 };
        self.crouch_k += (target_ck - self.crouch_k) * (1.0 - (-9.0 * dt).exp());

        if self.fall_t > 0.0 {
            self.fall_t = (self.fall_t - dt).max(0.0);
        }

        let mut footstep_vol = None;
        if self.flying {
            self.step_flying(dt, input, geo, free);
        } else if self.riding.is_some() {
            self.step_riding(dt, input, geo, colliders, state, free);
        } else if self.seated {
            self.step_seated(dt, input, geo, free);
        } else {
            footstep_vol = self.step_walking(dt, input, geo, colliders, state, free, binoc, npcs, vehicles);
        }

        // Unstick if pushed into non-walkable terrain
        if !self.flying && self.riding.is_none() && !self.seated && !walkable(geo, colliders, self.x, self.y) {
            self.stuck_t += dt;
            if self.stuck_t > 0.3 {
                let open = find_open(geo, colliders, self.x, self.y);
                self.x = open[0];
                self.y = open[1];
                self.z = ground_at(geo, self.x, self.y);
                self.stuck_t = 0.0;
            }
        } else {
            self.stuck_t = 0.0;
        }

        if !self.flying && self.riding.is_none() && !self.seated && self.on_ground {
            self.safe_pos = [self.x, self.y, self.z];
            self.safe_heading = self.heading;
        }
        state.player_pos = [self.x, self.y, self.z];
        footstep_vol
    }

    fn regen(&mut self, dt: f32, mult: f32) {
        self.stamina = (self.stamina + STAM_REGEN * mult * dt).clamp(0.0, 1.0);
    }

    fn step_flying(&mut self, dt: f32, input: &PlayerInput, geo: &GeoData, free: bool) {
        let ax_x = if free { input.move_right.clamp(-1.0, 1.0) } else { 0.0 };
        let ax_y = if free { input.move_fwd.clamp(-1.0, 1.0) } else { 0.0 };
        let raw_mag = ax_x.hypot(ax_y);
        let (ax_x, ax_y) = if raw_mag > 1.0 {
            (ax_x / raw_mag, ax_y / raw_mag)
        } else {
            (ax_x, ax_y)
        };

        let top = if input.sprint { FLY_FAST_SPEED } else { FLY_SPEED };
        let sy = self.yaw.sin();
        let cy = self.yaw.cos();
        let cp = self.pitch.cos();
        let sp = self.pitch.sin();

        // Forward follows pitch slightly when moving, plus Space/C for vertical thrust
        let mx = (sy * cp) * ax_y + cy * ax_x;
        let my = (cy * cp) * ax_y - sy * ax_x;
        let mut mz = sp * ax_y;
        if free && input.jump {
            mz += 1.0;
        }
        if free && input.crouch {
            mz -= 1.0;
        }
        let scale = (mx * mx + my * my + mz * mz).sqrt().max(1.0);
        let (mx, my, mz) = (mx / scale, my / scale, mz / scale);

        let k = 1.0 - (-12.0 * dt).exp();
        self.vx += (mx * top - self.vx) * k;
        self.vy += (my * top - self.vy) * k;
        self.vz += (mz * top - self.vz) * k;

        let [bx0, bx1, by0, by1] = geo.bounds;
        self.x = (self.x + self.vx * dt).clamp(bx0 + 4.0, bx1 - 4.0);
        self.y = (self.y + self.vy * dt).clamp(by0 + 4.0, by1 - 4.0);
        let floor_z = ground_at(geo, self.x, self.y) + 0.5;
        self.z = (self.z + self.vz * dt).clamp(floor_z, floor_z + 240.0);

        self.heading = FRAC_PI_2 - self.yaw;
        self.speed = self.vx.hypot(self.vy);
        self.on_ground = false;
        self.sprinting = input.sprint;
        self.regen(dt, 2.0);
    }

    fn step_walking(
        &mut self,
        dt: f32,
        input: &PlayerInput,
        geo: &GeoData,
        colliders: &ColliderGrid,
        state: &mut GameState,
        free: bool,
        binoc: bool,
        npcs: &[Npc],
        vehicles: &[Vehicle],
    ) -> Option<f32> {
        let ax_x = if free { input.move_right.clamp(-1.0, 1.0) } else { 0.0 };
        let ax_y = if free { input.move_fwd.clamp(-1.0, 1.0) } else { 0.0 };
        let raw_mag = ax_x.hypot(ax_y);
        let (ax_x, ax_y) = if raw_mag > 1.0 { (ax_x / raw_mag, ax_y / raw_mag) } else { (ax_x, ax_y) };
        let mag = raw_mag.min(1.0);
        let moving = mag > 0.05;

        let sy = self.yaw.sin();
        let cy = self.yaw.cos();
        let mx = sy * ax_y + cy * ax_x;
        let my = cy * ax_y - sy * ax_x;

        let no_drain = state.buffs.get("stamina").copied().unwrap_or(0.0) > 0.0;
        let sprinting = free
            && moving
            && !self.crouching
            && input.sprint
            && (no_drain || (!self.exhausted && self.stamina > 0.0));

        let speed_mult = if state.buffs.get("speed").copied().unwrap_or(0.0) > 0.0 {
            SPEED_BUFF_MULT
        } else {
            1.0
        };
        let top = (if sprinting {
            SPRINT_SPEED
        } else if self.crouching {
            WALK_SPEED * CROUCH_SPEED
        } else {
            WALK_SPEED
        }) * speed_mult;

        let k = 1.0 - (-ACCEL * dt).exp();
        self.vx += (mx * top - self.vx) * k;
        self.vy += (my * top - self.vy) * k;

        let (kx, ky) = if self.knock_t > 0.0 {
            let f = KNOCK_V * (self.knock_t / KNOCK_T);
            self.knock_t = (self.knock_t - dt).max(0.0);
            (self.knock_dir[0] * f, self.knock_dir[1] * f)
        } else {
            (0.0, 0.0)
        };

        let ox = self.x;
        let oy = self.y;
        let dx = (self.vx + kx) * dt;
        let dy = (self.vy + ky) * dt;

        if dx.abs() + dy.abs() > 1e-6 {
            let from = Vec2::new(ox, oy);
            let to = Vec2::new(ox + dx, oy + dy);
            let resolved = colliders.resolve_move(from, to, PLAYER_RADIUS);
            let h0 = ground_at(geo, ox, oy);
            let valid = |p: Vec2| {
                Self::can_stand(geo, colliders, p.x, p.y, ox, oy, h0)
                    && clear_of_actors(from, p, self.z, npcs, vehicles)
            };
            if valid(resolved) {
                self.x = resolved.x;
                self.y = resolved.y;
            } else {
                // Axis fallback sliding
                let rx = colliders.resolve_move(from, Vec2::new(ox + dx, oy), PLAYER_RADIUS);
                if dx.abs() > 1e-6 && valid(rx) {
                    self.x = rx.x;
                    self.y = rx.y;
                    self.vy = 0.0;
                } else {
                    let ry = colliders.resolve_move(from, Vec2::new(ox, oy + dy), PLAYER_RADIUS);
                    if dy.abs() > 1e-6 && valid(ry) {
                        self.x = ry.x;
                        self.y = ry.y;
                        self.vx = 0.0;
                    } else {
                        self.vx = 0.0;
                        self.vy = 0.0;
                    }
                }
            }
        }

        let md = (self.x - ox).hypot(self.y - oy);
        self.speed += (md / dt.max(1e-4) - self.speed) * (1.0 - (-12.0 * dt).exp());
        if self.speed < 0.05 {
            self.speed = 0.0;
        }
        state.stats.distance += md;

        if binoc || self.camera_mode == CameraMode::FirstPerson {
            self.heading = FRAC_PI_2 - self.yaw;
            self.turn_v = 0.0;
        } else if self.fall_t <= 0.0 && moving {
            let target_h = if md > 0.0001 {
                (self.y - oy).atan2(self.x - ox)
            } else {
                my.atan2(mx)
            };
            let wanted_turn = (wrap_pi(target_h - self.heading) * TURN_GAIN).clamp(-TURN_MAX, TURN_MAX);
            self.turn_v += (wanted_turn - self.turn_v) * (1.0 - (-TURN_LAG * dt).exp());
            self.heading = wrap_pi(self.heading + self.turn_v * dt);
        } else {
            self.turn_v *= (-14.0 * dt).exp();
            self.heading = wrap_pi(self.heading + self.turn_v * dt);
        }

        // Jump (with 0.10s coyote time) and ground follow
        let g = walking_height(geo, colliders, self.x, self.y);
        if self.on_ground {
            self.coyote_t = COYOTE_TIME;
        } else {
            self.coyote_t = (self.coyote_t - dt).max(0.0);
        }
        if self.jump_buf > 0.0 && (self.on_ground || self.coyote_t > 0.0) && free {
            self.on_ground = false;
            self.coyote_t = 0.0;
            self.vz = JUMP_V;
            self.jump_buf = 0.0;
        }
        if self.on_ground {
            if self.z - g > 0.35 + md * 1.5 {
                self.on_ground = false;
                self.vz = 0.0;
            } else {
                self.z = g;
            }
        }
        let mut footstep = None;
        if !self.on_ground {
            self.vz -= GRAVITY * dt;
            self.z += (self.vz + 0.5 * GRAVITY * dt) * dt;
            if self.z <= g {
                if self.vz < -4.0 {
                    footstep = Some(0.9);
                }
                self.z = g;
                self.vz = 0.0;
                self.on_ground = true;
                self.coyote_t = COYOTE_TIME;
                self.step_t = 0.2;
            }
        }

        if self.on_ground {
            self.gait_phase = (self.gait_phase + md * if sprinting { 2.3 } else { 3.2 })
                % std::f32::consts::TAU;
        }

        // Stamina
        self.sprinting = sprinting;
        if sprinting && self.speed > 1.0 {
            if !no_drain {
                self.stamina = (self.stamina - STAM_DRAIN * dt).max(0.0);
            }
        } else {
            self.regen(dt, 1.0);
        }
        if self.stamina <= 0.0 {
            self.exhausted = true;
        } else if self.stamina > STAM_RESUME {
            self.exhausted = false;
        }

        // Footsteps
        if self.on_ground && self.speed > 0.8 {
            let run = sprinting && self.speed > 3.6;
            let interval = if run {
                0.32
            } else if self.crouching {
                0.70
            } else {
                0.50
            };
            self.step_t += dt;
            if self.step_t >= interval {
                self.step_t = 0.0;
                footstep = Some(if run { 0.9 } else if self.crouching { 0.3 } else { 0.6 });
            }
        } else {
            self.step_t = self.step_t.max(0.25);
        }

        footstep
    }

    fn step_seated(&mut self, dt: f32, input: &PlayerInput, geo: &GeoData, free: bool) {
        self.vx = 0.0;
        self.vy = 0.0;
        self.speed = 0.0;
        self.sprinting = false;
        self.knock_t = 0.0;
        if let Some([sx, sy, sz, sh]) = self.seated_pos {
            self.x = sx;
            self.y = sy;
            self.z = sz;
            self.heading = sh;
        } else {
            self.z = ground_at(geo, self.x, self.y);
        }
        self.regen(dt, 3.0);
        if free && (input.move_fwd.hypot(input.move_right) > 0.2 || self.jump_buf > 0.0) {
            self.jump_buf = 0.0;
            self.seated = false;
            self.seated_pos = None;
        }
    }

    fn step_riding(
        &mut self,
        dt: f32,
        input: &PlayerInput,
        geo: &GeoData,
        colliders: &ColliderGrid,
        state: &mut GameState,
        free: bool,
    ) {
        let thr = if free { input.move_fwd.clamp(-1.0, 1.0) } else { 0.0 };
        let steer = if free { input.move_right.clamp(-1.0, 1.0) } else { 0.0 };
        let max = RIDE_MAX_SPEED;
        let rev_max = (max * 0.3).min(3.5);

        if thr > 0.1 {
            self.vehicle_speed = (self.vehicle_speed + RIDE_ACCEL * thr * dt).min(max * thr);
        } else if thr < -0.1 {
            if self.vehicle_speed > 0.3 {
                self.vehicle_speed = (self.vehicle_speed - RIDE_BRAKE * dt).max(0.0);
            } else {
                self.vehicle_speed =
                    (self.vehicle_speed + thr * RIDE_ACCEL * 0.6 * dt).max(-rev_max);
            }
        } else {
            let drag = (RIDE_DRAG + 0.08 * self.vehicle_speed.abs()) * dt;
            if self.vehicle_speed.abs() <= drag {
                self.vehicle_speed = 0.0;
            } else {
                self.vehicle_speed -= self.vehicle_speed.signum() * drag;
            }
        }
        self.vehicle_speed = self.vehicle_speed.clamp(-rev_max, max);

        let lead = (self.vehicle_speed.abs() / 3.0).clamp(0.0, 1.0)
            * (1.0 - 0.55 * (self.vehicle_speed.abs() / max).clamp(0.0, 1.0));
        let dir_sign = if self.vehicle_speed >= 0.0 { 1.0 } else { -1.0 };
        self.heading += -steer * 2.1 * lead * dt * dir_sign;

        let ox = self.x;
        let oy = self.y;
        if self.vehicle_speed.abs() > 1e-3 {
            let dx = self.heading.cos() * self.vehicle_speed * dt;
            let dy = self.heading.sin() * self.vehicle_speed * dt;
            let resolved = colliders.resolve_move(Vec2::new(ox, oy), Vec2::new(ox + dx, oy + dy), RIDE_RADIUS);
            let h0 = ground_at(geo, ox, oy);
            if Self::can_ride(
                geo,
                colliders,
                resolved.x,
                resolved.y,
                ox,
                oy,
                h0,
                self.heading,
                dir_sign,
            ) {
                self.x = resolved.x;
                self.y = resolved.y;
            } else {
                self.vehicle_speed *= -0.25;
                if self.vehicle_speed.abs() < 0.4 {
                    self.vehicle_speed = 0.0;
                }
            }
        }

        let md = (self.x - ox).hypot(self.y - oy);
        state.stats.distance += md;
        self.z = walking_height(geo, colliders, self.x, self.y);
        self.speed = self.vehicle_speed.abs();
        self.vx = self.heading.cos() * self.vehicle_speed;
        self.vy = self.heading.sin() * self.vehicle_speed;
        self.sprinting = false;
        self.regen(dt, 1.0);
        if self.stamina > STAM_RESUME {
            self.exhausted = false;
        }
        let target_roll = steer * (self.vehicle_speed / max).clamp(-1.0, 1.0) * 0.28;
        self.vehicle_roll += (target_roll - self.vehicle_roll) * (1.0 - (-8.0 * dt).exp());
    }

    pub fn safe_dismount_pos(&self, geo: &GeoData, colliders: &ColliderGrid) -> [f32; 2] {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        for r in [1.3_f32, 1.9, 2.7] {
            for a in [
                -FRAC_PI_2,
                FRAC_PI_2,
                PI,
                0.0,
                -FRAC_PI_4,
                FRAC_PI_4,
                -2.4,
                2.4,
            ] {
                let cx = self.x + (self.heading + a).cos() * r;
                let cy = self.y + (self.heading + a).sin() * r;
                if walkable(geo, colliders, cx, cy) {
                    return [cx, cy];
                }
            }
        }
        find_open(geo, colliders, self.x, self.y)
    }
}
