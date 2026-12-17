use geet_data::{map_to_world, world_to_map, GeoData};
use geet_sim::{CameraMode, PlayerState};
use geet_world::{Aabb, BuiltWorld};
use glam::{Mat4, Vec3};

#[derive(Debug, Clone)]
pub struct CameraData {
    pub pos: Vec3,
    pub target: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub view: Mat4,
    pub proj: Mat4,
    pub view_proj: Mat4,
    pub inv_view_proj: Mat4,
    pub frustum_planes: [[f32; 4]; 6],
    pub fov_y_rad: f32,
}

impl CameraData {
    /// Build camera matrices and 6-plane frustum from `PlayerState`, probing
    /// `BuiltWorld::colliders` and `BuiltWorld::ground_at` to prevent wall/ground clipping.
    /// `boom_dist_state` provides spring-damped 3rd-person boom smoothing (fast pull-in, gentle ease-out).
    pub fn from_player(
        player: &PlayerState,
        world: &BuiltWorld,
        geo: &GeoData,
        aspect: f32,
        user_fov_deg: f32,
        dt: f32,
        boom_dist_state: &mut f32,
    ) -> Self {
        let safe_aspect = aspect.max(0.01);
        let safe_dt = dt.clamp(0.0, 0.05);
        let forward = yaw_pitch_forward(player.yaw, player.pitch);
        let right_horiz = Vec3::new(player.yaw.cos(), 0.0, player.yaw.sin()).normalize_or_zero();
        let player_world = map_to_world(player.x, player.y, player.z);
        let crouch_drop = player.crouch_k * 0.48;
        let head = player_world + Vec3::new(0.0, 1.62 - crouch_drop, 0.0);
        let base_fov = user_fov_deg.clamp(50.0, 100.0);

        let (cam_pos, target, fov_deg) = match player.camera_mode {
            CameraMode::FirstPerson => {
                *boom_dist_state = player.camera_dist.clamp(2.4, 12.0);
                (head, head + forward * 12.0, base_fov)
            }
            CameraMode::Binocular => {
                let fov = 18.0_f32;
                (head, head + forward * 30.0, fov)
            }
            CameraMode::ThirdPerson => {
                let desired_dist = player.camera_dist.clamp(2.4, 12.0);
                // Slight over-the-right-shoulder framing so the player stays crisp and clear
                let offset = right_horiz * 0.28;
                let shoulder = if world.colliders.blocked_by_seg(world_to_map(head + offset), 0.30) {
                    Vec3::ZERO
                } else {
                    offset
                };
                let pivot = head + shoulder + Vec3::new(0.0, 0.14, 0.0);
                let boom_dir = (-forward + Vec3::new(0.0, 0.16, 0.0)).normalize_or_zero();

                // Step along the camera boom to stop smoothly before any building/wall collider
                let steps = (desired_dist / 0.12).ceil() as usize;
                let mut safe_dist = desired_dist;
                if !player.flying {
                    for i in 1..=steps {
                        let t = (i as f32 / steps as f32) * desired_dist;
                        let probe = pivot + boom_dir * t;
                        let map_p = world_to_map(probe);
                        if world.colliders.blocked_by_seg(map_p, 0.34) {
                            safe_dist = ((i - 1) as f32 / steps as f32) * desired_dist;
                            break;
                        }
                    }
                }

                // Retract immediately at walls. Only ease back out into clear space.
                *boom_dist_state = smooth_boom(*boom_dist_state, safe_dist, safe_dt);

                let mut pos = pivot + boom_dir * (*boom_dist_state);
                let cam_map = world_to_map(pos);
                let ground_y = world.ground_at(geo, cam_map.x, cam_map.y);
                if pos.y < ground_y + 0.45 {
                    pos.y = ground_y + 0.45;
                }

                (pos, pivot + forward * 4.5, (base_fov - 4.0).clamp(52.0, 92.0))
            }
        };

        let fov_y_rad = fov_deg.to_radians();
        let view = Mat4::look_at_rh(cam_pos, target, Vec3::Y);
        let proj = Mat4::perspective_rh(fov_y_rad, safe_aspect, 0.15, 1600.0);
        let view_proj = proj * view;
        let inv_view_proj = view_proj.inverse();
        let frustum_planes = extract_frustum_planes(&view_proj);

        let view_fwd = (target - cam_pos).normalize_or_zero();
        let right = view_fwd.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(view_fwd).normalize_or_zero();

        Self {
            pos: cam_pos,
            target,
            forward: view_fwd,
            right,
            up,
            view,
            proj,
            view_proj,
            inv_view_proj,
            frustum_planes,
            fov_y_rad,
        }
    }
}

fn smooth_boom(current: f32, limit: f32, dt: f32) -> f32 {
    if current < 0.0 || current >= limit {
        limit
    } else {
        current + (limit - current) * (1.0 - (-7.5 * dt).exp())
    }
}

#[inline]
pub fn yaw_pitch_forward(yaw: f32, pitch: f32) -> Vec3 {
    let cp = pitch.cos();
    Vec3::new(yaw.sin() * cp, pitch.sin(), -yaw.cos() * cp).normalize_or_zero()
}

/// Extract 6 normalized frustum planes `[a, b, c, d]` (ax + by + cz + d >= 0 is inside)
/// from a column-major `view_proj` matrix using wgpu's `[0, 1]` NDC depth range.
pub fn extract_frustum_planes(vp: &Mat4) -> [[f32; 4]; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);

    let raw = [
        r3 + r0, // Left
        r3 - r0, // Right
        r3 + r1, // Bottom
        r3 - r1, // Top
        r2,      // Near (z >= 0 in wgpu)
        r3 - r2, // Far (z <= w)
    ];

    let mut planes = [[0.0_f32; 4]; 6];
    for (i, p) in raw.iter().enumerate() {
        let len = Vec3::new(p.x, p.y, p.z).length().max(1e-8);
        planes[i] = [p.x / len, p.y / len, p.z / len, p.w / len];
    }
    planes
}

/// Fast p-vertex AABB vs 6-plane frustum intersection test.
#[inline]
pub fn aabb_in_frustum(planes: &[[f32; 4]; 6], aabb: &Aabb) -> bool {
    for &[nx, ny, nz, d] in planes {
        let px = if nx >= 0.0 { aabb.max.x } else { aabb.min.x };
        let py = if ny >= 0.0 { aabb.max.y } else { aabb.min.y };
        let pz = if nz >= 0.0 { aabb.max.z } else { aabb.min.z };
        if nx * px + ny * py + nz * pz + d < 0.0 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boom_never_eases_through_walls() {
        assert_eq!(smooth_boom(5.2, 5.0, 0.016), 5.0);
        assert_eq!(smooth_boom(5.2, 0.0, 0.016), 0.0);
        assert!((0.0..1.0).contains(&smooth_boom(0.0, 5.2, 0.016)));
    }

    #[test]
    fn frustum_culling_accepts_origin_and_rejects_behind() {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 2.0, 10.0), Vec3::ZERO, Vec3::Y);
        let proj = Mat4::perspective_rh(60.0_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0);
        let vp = proj * view;
        let planes = extract_frustum_planes(&vp);

        let inside = Aabb {
            min: Vec3::new(-1.0, -1.0, -1.0),
            max: Vec3::new(1.0, 1.0, 1.0),
        };
        assert!(aabb_in_frustum(&planes, &inside));

        let behind = Aabb {
            min: Vec3::new(-1.0, -1.0, 20.0),
            max: Vec3::new(1.0, 1.0, 22.0),
        };
        assert!(!aabb_in_frustum(&planes, &behind));
    }

    #[test]
    fn ortho_light_frustum_culls_outside_cascade() {
        let view = Mat4::look_at_rh(Vec3::new(0.0, 100.0, 0.0), Vec3::ZERO, Vec3::Z);
        let proj = Mat4::orthographic_rh(-48.0, 48.0, -48.0, 48.0, 10.0, 300.0);
        let planes = extract_frustum_planes(&(proj * view));

        let near_box = Aabb {
            min: Vec3::new(-5.0, 0.0, -5.0),
            max: Vec3::new(5.0, 10.0, 5.0),
        };
        assert!(aabb_in_frustum(&planes, &near_box));

        let far_outside = Aabb {
            min: Vec3::new(80.0, 0.0, 80.0),
            max: Vec3::new(90.0, 10.0, 90.0),
        };
        assert!(!aabb_in_frustum(&planes, &far_outside));
    }
}
