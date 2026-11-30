//! Orbit camera: rotates around a target point, pans the target, zooms
//! towards the cursor.

use glam::{Mat4, Vec2, Vec3};
use mv_core::Aabb;

/// Vertical field of view, unless a file's camera sets another.
pub const FOV_Y: f32 = 40.0 * std::f32::consts::PI / 180.0;
/// Starting view angles, matching the thumbnail's three-quarter view.
const HOME_YAW: f32 = 35.0 * std::f32::consts::PI / 180.0;
const HOME_PITCH: f32 = 20.0 * std::f32::consts::PI / 180.0;
/// How much larger than the model the framed view is.
const MARGIN: f32 = 1.12;
/// Distance factor per zoom step (one mouse-wheel notch).
pub const ZOOM_STEP: f32 = 0.85;
const PITCH_LIMIT: f32 = 89.0 * std::f32::consts::PI / 180.0;

/// A world axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    pub target: Vec3,
    /// Angle around the vertical axis; 0 looks at the model's front (+Z).
    pub yaw: f32,
    /// Angle above the horizon.
    pub pitch: f32,
    pub distance: f32,
    /// Radius of the model's bounding sphere; scales clip planes and zoom limits.
    pub scene_radius: f32,
    /// Vertical field of view in radians.
    pub fov_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: HOME_YAW,
            pitch: HOME_PITCH,
            distance: 3.0,
            scene_radius: 1.0,
            fov_y: FOV_Y,
        }
    }
}

impl OrbitCamera {
    /// The home view of a model: three-quarter angle, whole model in view.
    pub fn home(bounds: &Aabb, aspect: f32) -> Self {
        let mut cam = Self {
            scene_radius: bounds.radius().max(1e-4),
            ..Self::default()
        };
        cam.frame(bounds, aspect);
        cam
    }

    /// Keeps the angles and moves so the whole model is in view: the eight
    /// corners of its bounding box fit the viewport with a small margin.
    pub fn frame(&mut self, bounds: &Aabb, aspect: f32) {
        self.target = bounds.center();
        self.scene_radius = bounds.radius().max(1e-4);
        let back = self.back();
        let (right, up) = self.basis();
        let ty = (self.fov_y * 0.5).tan() / MARGIN;
        let tx = ty * aspect.max(1e-3);
        let mut distance: f32 = 0.0;
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 {
                    bounds.min.x
                } else {
                    bounds.max.x
                },
                if i & 2 == 0 {
                    bounds.min.y
                } else {
                    bounds.max.y
                },
                if i & 4 == 0 {
                    bounds.min.z
                } else {
                    bounds.max.z
                },
            );
            let d = corner - self.target;
            let fit = d.dot(back) + (d.dot(right).abs() / tx).max(d.dot(up).abs() / ty);
            distance = distance.max(fit);
        }
        self.distance = if distance > 0.0 {
            distance
        } else {
            mv_core::framing_distance(self.scene_radius, self.fov_y, aspect)
        };
    }

    /// Direction from the target to the eye.
    fn back(&self) -> Vec3 {
        Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.cos() * self.pitch.cos(),
        )
    }

    pub fn eye(&self) -> Vec3 {
        self.target + self.back() * self.distance
    }

    /// Camera right and up vectors in world space.
    pub fn basis(&self) -> (Vec3, Vec3) {
        let forward = -self.back();
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        (right, right.cross(forward))
    }

    pub fn view(&self) -> Mat4 {
        let (_, up) = self.basis();
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, up)
    }

    pub fn proj(&self, aspect: f32) -> Mat4 {
        let r = self.scene_radius;
        let near = (self.distance - r * 2.0)
            .max(self.distance * 0.002)
            .max(r * 1e-5);
        let far = (self.distance + r * 4.0).max(near * 10.0);
        glam::camera::rh::proj::directx::perspective(self.fov_y, aspect.max(1e-3), near, far)
    }

    /// Looks along a world axis at the same target and distance: from +X,
    /// −X, +Y (top), −Y (bottom), +Z (front) or −Z (back). Top and bottom
    /// stop at the pitch limit so the camera keeps an up direction.
    pub fn look_from(&mut self, axis: Axis, positive: bool) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let (yaw, pitch) = match (axis, positive) {
            (Axis::X, true) => (FRAC_PI_2, 0.0),
            (Axis::X, false) => (-FRAC_PI_2, 0.0),
            (Axis::Y, true) => (0.0, PITCH_LIMIT),
            (Axis::Y, false) => (0.0, -PITCH_LIMIT),
            (Axis::Z, true) => (0.0, 0.0),
            (Axis::Z, false) => (PI, 0.0),
        };
        self.yaw = yaw;
        self.pitch = pitch;
    }

    /// Direction from the target to the eye (unit length).
    pub fn back_dir(&self) -> Vec3 {
        self.back()
    }

    /// Direction towards the key light, fixed in the world: above and to the
    /// left as seen from the home view, slightly in front of the model, so
    /// the home view looks lit from the upper left and orbiting moves the
    /// camera around a still light.
    pub fn key_light() -> Vec3 {
        let home = Self::default();
        let (right, up) = home.basis();
        (-right * 0.45 + up * 0.75 + home.back() * 0.6).normalize()
    }

    /// The camera `t` (0..1) of the way from `self` to `to`: yaw the short
    /// way round, distance geometrically so the zoom looks even.
    pub fn lerp(&self, to: &OrbitCamera, t: f32) -> OrbitCamera {
        use std::f32::consts::{PI, TAU};
        let dyaw = (to.yaw - self.yaw + PI).rem_euclid(TAU) - PI;
        let ratio = (to.distance / self.distance.max(1e-9)).max(1e-9);
        OrbitCamera {
            target: self.target.lerp(to.target, t),
            yaw: self.yaw + dyaw * t,
            pitch: self.pitch + (to.pitch - self.pitch) * t,
            distance: self.distance * ratio.powf(t),
            scene_radius: to.scene_radius,
            fov_y: self.fov_y + (to.fov_y - self.fov_y) * t,
        }
    }

    /// The orbit view closest to a camera placed by `world` (looking along
    /// its −Z) with a vertical field of view of `fov_y`: same eye and
    /// direction, orbiting the point in front of it level with the model's
    /// centre. An orbit camera has no roll, so a rolled camera is shown
    /// level.
    pub fn from_camera(world: Mat4, fov_y: f32, bounds: &Aabb) -> OrbitCamera {
        let eye = world.transform_point3(Vec3::ZERO);
        let forward = (-world.transform_vector3(Vec3::Z)).normalize_or(Vec3::NEG_Z);
        let back = -forward;
        let radius = bounds.radius().max(1e-4);
        let distance = (bounds.center() - eye).dot(forward).max(radius * 0.1);
        OrbitCamera {
            target: eye + forward * distance,
            yaw: back.x.atan2(back.z),
            pitch: back
                .y
                .clamp(-1.0, 1.0)
                .asin()
                .clamp(-PITCH_LIMIT, PITCH_LIMIT),
            distance,
            scene_radius: radius,
            fov_y: fov_y.clamp(1f32.to_radians(), 170f32.to_radians()),
        }
    }

    /// Rotates by a mouse drag of `delta` physical pixels.
    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw -= delta.x * 0.008;
        self.pitch = (self.pitch + delta.y * 0.008).clamp(-PITCH_LIMIT, PITCH_LIMIT);
    }

    /// Moves the target so the point under the cursor follows a drag of
    /// `delta` pixels in a viewport `height` pixels tall.
    pub fn pan(&mut self, delta: Vec2, height: f32) {
        let (right, up) = self.basis();
        let units_per_pixel = 2.0 * self.distance * (self.fov_y * 0.5).tan() / height.max(1.0);
        self.target += (-right * delta.x + up * delta.y) * units_per_pixel;
    }

    /// Zooms by `steps` (positive = closer) towards the cursor at `ndc`
    /// (−1..1, y up) in a viewport with the given aspect ratio.
    pub fn zoom(&mut self, steps: f32, ndc: Vec2, aspect: f32) {
        let factor = ZOOM_STEP.powf(steps);
        let min = self.scene_radius * 1e-3;
        let max = self.scene_radius * 100.0;
        let new_distance = (self.distance * factor).clamp(min, max);
        let factor = new_distance / self.distance;
        // Point under the cursor on the plane through the target facing the camera.
        let (right, up) = self.basis();
        let half_h = (self.fov_y * 0.5).tan() * self.distance;
        let under_cursor = self.target + right * ndc.x * half_h * aspect + up * ndc.y * half_h;
        self.target = under_cursor + (self.target - under_cursor) * factor;
        self.distance = new_distance;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_box() -> Aabb {
        Aabb {
            min: Vec3::splat(-1.0),
            max: Vec3::splat(1.0),
        }
    }

    #[test]
    fn home_view_contains_the_model() {
        let cam = OrbitCamera::home(&unit_box(), 1.5);
        let vp = cam.proj(1.5) * cam.view();
        for i in 0..8 {
            let c = Vec3::new(
                if i & 1 == 0 { -1.0 } else { 1.0 },
                if i & 2 == 0 { -1.0 } else { 1.0 },
                if i & 4 == 0 { -1.0 } else { 1.0 },
            );
            let p = vp.project_point3(c);
            assert!(p.x.abs() <= 1.0 && p.y.abs() <= 1.0, "{c} -> {p}");
            assert!((0.0..=1.0).contains(&p.z), "{c} depth {}", p.z);
        }
    }

    #[test]
    fn zoom_at_centre_keeps_target() {
        let mut cam = OrbitCamera::home(&unit_box(), 1.0);
        let before = cam.target;
        let d = cam.distance;
        cam.zoom(1.0, Vec2::ZERO, 1.0);
        assert!(cam.target.distance(before) < 1e-5);
        assert!(cam.distance < d);
    }

    #[test]
    fn look_from_axes() {
        let mut cam = OrbitCamera::default();
        for (axis, dir) in [(Axis::X, Vec3::X), (Axis::Y, Vec3::Y), (Axis::Z, Vec3::Z)] {
            cam.look_from(axis, true);
            assert!(cam.back().dot(dir) > 0.99, "{axis:?}");
            cam.look_from(axis, false);
            assert!(cam.back().dot(-dir) > 0.99, "-{axis:?}");
        }
    }

    #[test]
    fn lerp_takes_the_short_way_and_ends_on_target() {
        let a = OrbitCamera {
            yaw: 170f32.to_radians(),
            distance: 1.0,
            ..OrbitCamera::default()
        };
        let b = OrbitCamera {
            yaw: -170f32.to_radians(),
            distance: 4.0,
            target: Vec3::X,
            ..OrbitCamera::default()
        };
        // Halfway is at 180 degrees, not through 0, and at distance 2.
        let mid = a.lerp(&b, 0.5);
        assert!(
            (mid.yaw.cos() + 1.0).abs() < 1e-4,
            "{}",
            mid.yaw.to_degrees()
        );
        assert!((mid.distance - 2.0).abs() < 1e-4);
        let end = a.lerp(&b, 1.0);
        assert!(end.back().distance(b.back()) < 1e-4);
        assert!(end.target.distance(b.target) < 1e-6 && (end.distance - 4.0).abs() < 1e-4);
    }

    #[test]
    fn key_light_is_above_and_fixed() {
        let l = OrbitCamera::key_light();
        assert!(l.y > 0.5 && (l.length() - 1.0).abs() < 1e-5);
        assert_eq!(l, OrbitCamera::key_light());
    }

    #[test]
    fn pitch_is_clamped() {
        let mut cam = OrbitCamera::default();
        cam.orbit(Vec2::new(0.0, 1e6));
        assert!(cam.pitch <= PITCH_LIMIT);
    }

    #[test]
    fn from_a_file_camera() {
        let bounds = Aabb {
            min: Vec3::splat(-1.0),
            max: Vec3::splat(1.0),
        };
        // At +Z 5, looking at the origin (down −Z), as glTF cameras do.
        let world = Mat4::from_translation(Vec3::new(0.0, 0.0, 5.0));
        let cam = OrbitCamera::from_camera(world, 0.5, &bounds);
        assert!((cam.eye() - Vec3::new(0.0, 0.0, 5.0)).length() < 1e-4);
        assert!(cam.target.length() < 1e-4);
        assert!(cam.yaw.abs() < 1e-4 && cam.pitch.abs() < 1e-4);
        assert_eq!(cam.fov_y, 0.5);
        // Turned to look along −X from +X 3.
        let world = Mat4::from_translation(Vec3::new(3.0, 0.0, 0.0))
            * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let cam = OrbitCamera::from_camera(world, 0.5, &bounds);
        assert!((cam.eye() - Vec3::new(3.0, 0.0, 0.0)).length() < 1e-4);
        assert!((cam.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    }
}
